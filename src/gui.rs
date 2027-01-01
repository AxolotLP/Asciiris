//! Interface
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Align2, Color32, Key, Layout, RichText, Sense, TextureHandle};
use eframe::egui::{TextureOptions, ViewportCommand, vec2};

use crate::convert::{self, CHARSETS, Rgb, Settings};
use crate::desktop::Menu;
use crate::device::{self, Device};
#[cfg(target_os = "linux")]
use crate::dnd;
use crate::lang::{self, LANGUAGES, texts};
use crate::system::{self, show_file, user_dir};
use crate::video::{Engine, Frame, Shared, Sink, Source};

const NAME: &str = "Asciiris";
const DARK: Color32 = Color32::from_rgb(20, 22, 20);
const GREEN: Color32 = Color32::from_rgb(0, 122, 58);
const RED: Color32 = Color32::from_rgb(170, 35, 45);
const SIZES: [(&str, (usize, usize)); 2] = [
    ("HD (1280 × 720)", (1280, 720)),
    ("Full HD (1920 × 1080)", (1920, 1080)),
];
const VIDEO_EXT: [&str; 9] = [
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "mpg", "ogv", "gif",
];

/// Settings as shown in the interface
#[derive(Clone, PartialEq)]
struct Form {
    cols: u32,
    charset: usize,
    own: String,
    color: usize,
    custom: [u8; 3],
    light: bool,
    auto: bool,
    invert: bool,
    brightness: i32,
    contrast: i32,
    size: usize,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            cols: 140,
            charset: 0,
            own: " .oO@".into(),
            color: 0,
            custom: [255, 90, 140],
            light: false,
            auto: true,
            invert: false,
            brightness: 0,
            contrast: 0,
            size: 0,
        }
    }
}

impl Form {
    fn settings(&self) -> Settings {
        Settings {
            cols: self.cols,
            charset: CHARSETS
                .get(self.charset)
                .copied()
                .unwrap_or(&self.own)
                .into(),
            color: match self.color {
                0 => None,
                1 if self.light => Some([0; 3]),
                1 => Some([255; 3]),
                2 => Some([0, 255, 90]),
                3 => Some([255, 176, 0]),
                _ => Some(self.custom),
            },
            light_bg: self.light,
            invert: self.invert,
            auto: self.auto,
            brightness: self.brightness,
            contrast: self.contrast,
            size: SIZES[self.size].1,
        }
    }
}

enum Msg {
    Open(PathBuf),
    DialogClosed,
    #[cfg(target_os = "linux")]
    Hover(bool),
    Cameras(Vec<Device>),
    Saved(Result<PathBuf, String>),
    SetUp(Result<bool, String>),
}

enum Dialog {
    Error(String),
    SetUp,
}

pub struct App {
    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    form: Form,
    mirror: bool,
    original: bool,
    cameras: Vec<Device>,
    /// The first search for cameras is still running
    first: bool,
    /// Device files at the last look, to notice cameras being plugged in
    paths: Vec<PathBuf>,
    looked: Instant,
    source: Source,
    shared: Arc<Shared>,
    engine: Option<Engine>,
    shown: Option<Arc<Frame>>,
    texture: Option<TextureHandle>,
    /// File and start time of the current recording
    recording: Option<(PathBuf, Instant)>,
    saving: bool,
    setting_up: bool,
    file_dialog: bool,
    hover: bool,
    fullscreen: bool,
    dialog: Option<Dialog>,
    status: Option<(String, Option<PathBuf>, Instant)>,
    #[cfg(target_os = "linux")]
    listener: Option<dnd::Listener>,
    /// Set when there is no menu entry yet
    pub menu: Option<Menu>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, file: Option<PathBuf>) -> Self {
        let (tx, rx) = channel();
        let ctx = cc.egui_ctx.clone();
        style(&ctx);
        #[cfg(target_os = "linux")]
        let listener = wayland_display(cc).and_then(|display| {
            let (tx, ctx) = (tx.clone(), ctx.clone());
            // SAFETY: the window owns the connection, on_exit stops the listener before it goes
            unsafe {
                dnd::Listener::new(display, move |e| {
                    _ = match e {
                        dnd::Event::Hover(h) => tx.send(Msg::Hover(h)),
                        dnd::Event::Files(f) => match f.into_iter().next() {
                            Some(p) => tx.send(Msg::Open(p)),
                            None => Ok(()),
                        },
                    };
                    ctx.request_repaint();
                })
            }
        });
        // Elsewhere this takes too long to wait for it
        let cameras = if cfg!(target_os = "linux") {
            device::cameras()
        } else {
            Vec::new()
        };
        let source = match (file, cameras.first()) {
            (Some(f), _) => Source::Video(f),
            (None, Some(c)) => Source::Camera(c.path.clone()),
            (None, None) => Source::Test,
        };
        let mut app = Self {
            ctx,
            tx,
            rx,
            form: Form::default(),
            mirror: true,
            original: false,
            cameras,
            first: !cfg!(target_os = "linux"),
            paths: device::paths(),
            looked: Instant::now(),
            source: source.clone(),
            shared: Arc::default(),
            engine: None,
            shown: None,
            texture: None,
            recording: None,
            saving: false,
            setting_up: false,
            file_dialog: false,
            hover: false,
            fullscreen: false,
            dialog: None,
            status: None,
            #[cfg(target_os = "linux")]
            listener,
            menu: Menu::find().filter(Menu::is_missing),
        };
        app.start(source);
        if app.first {
            app.look();
        }
        app
    }

    /// Works in the background, the result comes back as a message
    fn background(&self, job: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    /// Searches for cameras
    fn look(&self) {
        self.background(|| Msg::Cameras(device::cameras()));
    }

    fn say(&mut self, text: impl Into<String>, file: Option<PathBuf>) {
        self.status = Some((text.into(), file, Instant::now()));
    }

    pub fn start(&mut self, source: Source) {
        // Only cameras show people the way they know themselves from a mirror
        self.mirror = matches!(source, Source::Camera(_));
        self.source = source;
        self.apply();
        self.engine = None; // stop the old one first, it may use the same camera
        self.texture = None;
        self.shown = None;
        let ctx = self.ctx.clone();
        self.engine = Some(Engine::start(
            self.source.clone(),
            Arc::clone(&self.shared),
            move || ctx.request_repaint(),
        ));
    }

    /// Passes the settings on to the running picture
    fn apply(&self) {
        *self.shared.settings.lock().unwrap() = self.form.settings();
        self.shared.mirror.store(self.mirror, Relaxed);
    }

    fn choose_video(&mut self) {
        if self.file_dialog {
            return;
        }
        self.file_dialog = true;
        self.background(|| {
            let exts: Vec<String> = VIDEO_EXT
                .iter()
                .flat_map(|e| [(*e).to_owned(), e.to_uppercase()])
                .collect();
            rfd::FileDialog::new()
                .set_title(&texts().open_video)
                .add_filter(&texts().videos, &exts)
                .add_filter(&texts().filter_all, &["*"])
                .set_directory(user_dir(true))
                .pick_file()
                .map_or(Msg::DialogClosed, Msg::Open)
        });
    }

    fn camera_running(&self) -> bool {
        self.shared.camera.lock().unwrap().is_some()
    }

    fn start_camera(&mut self) {
        let Some(d) = device::virtual_camera() else {
            self.dialog = Some(Dialog::SetUp);
            return;
        };
        match Sink::camera(&d, SIZES[self.form.size].1) {
            Ok(s) => {
                *self.shared.camera.lock().unwrap() = Some(s);
                self.say(texts().cam_hint.replace("{name}", &d.name), None);
            }
            Err(e) => self.dialog = Some(Dialog::Error(e)),
        }
    }

    fn stop_camera(&self) {
        let sink = self.shared.camera.lock().unwrap().take();
        if let Some(s) = sink {
            std::thread::spawn(move || s.close());
        }
    }

    fn take_photo(&mut self) {
        let Some(f) = self.shown.clone() else { return };
        let path = new_file("png");
        self.background(move || {
            let (w, h) = (f.ascii.w as u32, f.ascii.h as u32);
            let r = image::save_buffer(&path, &f.ascii.data, w, h, image::ColorType::Rgb8);
            Msg::Saved(r.map(|()| path).map_err(|e| e.to_string()))
        });
    }

    fn start_recording(&mut self) {
        let path = new_file("mp4");
        match Sink::recording(&path, SIZES[self.form.size].1) {
            Ok(s) => {
                *self.shared.recording.lock().unwrap() = Some(s);
                self.recording = Some((path, Instant::now()));
            }
            Err(e) => self.dialog = Some(Dialog::Error(e)),
        }
    }

    fn stop_recording(&mut self) {
        let sink = self.shared.recording.lock().unwrap().take();
        if let (Some(s), Some((path, _))) = (sink, self.recording.take()) {
            self.saving = true;
            self.background(move || Msg::Saved(s.close().map(|()| path)));
        }
    }

    fn receive(&mut self, msg: Msg) {
        match msg {
            Msg::Open(p) => {
                self.file_dialog = false;
                self.start(Source::Video(p));
            }
            Msg::DialogClosed => self.file_dialog = false,
            #[cfg(target_os = "linux")]
            Msg::Hover(h) => self.hover = h,
            Msg::Cameras(list) => {
                self.cameras = list;
                if std::mem::take(&mut self.first)
                    && self.source == Source::Test
                    && let Some(c) = self.cameras.first()
                {
                    self.start(Source::Camera(c.path.clone()));
                }
            }
            Msg::Saved(r) => {
                self.saving = false;
                match r {
                    Ok(p) => {
                        let name = p.file_name().unwrap_or_default().to_string_lossy();
                        let text = texts().saved_as.replace("{name}", &name);
                        self.say(text, Some(p));
                    }
                    Err(e) => {
                        let text = format!("{}\n\n{e}", texts().err_save);
                        self.dialog = Some(Dialog::Error(text));
                    }
                }
            }
            Msg::SetUp(r) => {
                self.setting_up = false;
                match r {
                    Ok(true) => {
                        self.dialog = None;
                        self.start_camera();
                    }
                    Ok(false) => self.dialog = None,
                    Err(e) => {
                        let text = format!("{}\n\n{e}", texts().setup_failed);
                        self.dialog = Some(Dialog::Error(text));
                    }
                }
            }
        }
    }

    fn update(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.receive(msg);
        }
        // Under X11 egui reports the files itself
        let dropped = self
            .ctx
            .input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(p) = dropped {
            self.start(Source::Video(p));
        }
        if self.looked.elapsed() > Duration::from_secs(2) {
            self.looked = Instant::now();
            let paths = device::paths();
            if paths != self.paths {
                self.paths = paths;
                self.look();
            }
        }
        self.ctx.request_repaint_after(Duration::from_secs(2));
        if self.camera_failed() {
            let sink = self.shared.camera.lock().unwrap().take();
            let e = sink.and_then(|s| s.close().err()).unwrap_or_default();
            let text = format!("{}\n\n{e}", texts().err_camera);
            self.dialog = Some(Dialog::Error(text));
        }
        let failed = |s: &Option<Sink>| s.as_ref().is_some_and(Sink::failed);
        if failed(&self.shared.recording.lock().unwrap()) {
            self.stop_recording();
        }
        let latest = self.shared.latest.lock().unwrap().clone();
        if let Some(f) = latest
            && self.shown.as_ref().is_none_or(|s| !Arc::ptr_eq(s, &f))
        {
            let im: &Rgb = if self.original { &f.original } else { &f.ascii };
            let im = egui::ColorImage::from_rgb([im.w, im.h], &im.data);
            match &mut self.texture {
                Some(t) => t.set(im, TextureOptions::LINEAR),
                None => {
                    let t = self.ctx.load_texture("live", im, TextureOptions::LINEAR);
                    self.texture = Some(t);
                }
            }
            self.shown = Some(f);
        }
        if self.dialog.is_none() {
            let (f11, escape) = self
                .ctx
                .input(|i| (i.key_pressed(Key::F11), i.key_pressed(Key::Escape)));
            if f11 || (escape && self.fullscreen) {
                self.toggle_fullscreen();
            }
        }
    }

    fn camera_failed(&self) -> bool {
        let camera = self.shared.camera.lock().unwrap();
        camera.as_ref().is_some_and(Sink::failed)
    }

    fn toggle_fullscreen(&mut self) {
        self.fullscreen = !self.fullscreen;
        self.ctx
            .send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
    }

    fn preview(&mut self, ui: &mut egui::Ui) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &texts().preview));
        let ppp = ui.ctx().pixels_per_point();
        let paint = ui.painter_at(rect);
        let round = if self.fullscreen { 0.0 } else { 6.0 };
        paint.rect_filled(rect, round, DARK);
        if let Some(t) = &self.texture {
            let size = t.resolution_vec2();
            let k = (rect.width() / size.x).min(rect.height() / size.y);
            // Align to whole pixels, otherwise the characters get blurry
            let min = rect.center() - size * k / 2.0;
            let min = egui::pos2((min.x * ppp).round() / ppp, (min.y * ppp).round() / ppp);
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            paint.image(
                t.id(),
                egui::Rect::from_min_size(min, size * k),
                uv,
                Color32::WHITE,
            );
        }
        let hover = self.hover || self.ctx.input(|i| !i.raw.hovered_files.is_empty());
        let error = self.shared.error.lock().unwrap().clone();
        let t = texts();
        let hint = if hover {
            t.release.clone()
        } else if let Some(e) = &error {
            format!("{}\n{e}\n\n{}", t.err_source, t.retry)
        } else if self.texture.is_none() {
            t.starting.clone()
        } else {
            String::new()
        };
        if !hint.is_empty() {
            paint.rect_filled(rect, round, Color32::from_black_alpha(170));
            let font = egui::FontId::proportional(17.0);
            let color = Color32::from_rgb(200, 208, 200);
            let text = paint.layout(hint, font, color, rect.width() - 40.0);
            let at = Align2::CENTER_CENTER.anchor_size(rect.center(), text.size());
            paint.galley(at.min, text, color);
        }
        if hover {
            let line = egui::Stroke::new(3.0, Color32::from_rgb(0, 200, 90));
            paint.rect_stroke(rect, 6.0, line, egui::StrokeKind::Inside);
        }
        if let Some((_, start)) = &self.recording {
            let s = start.elapsed().as_secs();
            let at = rect.left_top() + vec2(18.0, 18.0);
            let time = format!("{}:{:02}", s / 60, s % 60);
            let font = egui::FontId::proportional(17.0);
            let text = paint.layout_no_wrap(time, font, Color32::WHITE);
            let back = egui::Rect::from_min_size(at, text.size() + vec2(38.0, 12.0));
            paint.rect_filled(back, 6.0, Color32::from_black_alpha(190));
            let dot = back.left_center() + vec2(16.0, 0.0);
            paint.circle_filled(dot, 6.0, Color32::from_rgb(255, 60, 70));
            paint.galley(at + vec2(28.0, 6.0), text, Color32::WHITE);
        }
        if response.double_clicked() {
            self.toggle_fullscreen();
        } else if response.clicked() && error.is_some() {
            self.start(self.source.clone());
        }
    }

    fn source(&mut self, ui: &mut egui::Ui) {
        let t = texts();
        let name = match &self.source {
            Source::Test => t.test_picture.clone(),
            Source::Camera(p) => {
                let c = self.cameras.iter().find(|c| c.path == *p);
                c.map_or_else(|| p.display().to_string(), |c| c.name.clone())
            }
            Source::Video(p) => p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        };
        let mut new = None;
        let mut video = false;
        row(ui, &t.source, |ui, id| {
            let r = egui::ComboBox::from_id_salt("source")
                .width(ui.available_width())
                .truncate()
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for c in &self.cameras {
                        let s = Source::Camera(c.path.clone());
                        if ui.selectable_label(self.source == s, &c.name).clicked() {
                            new = Some(s);
                        }
                    }
                    let test = self.source == Source::Test;
                    if ui.selectable_label(test, &t.test_picture).clicked() {
                        new = Some(Source::Test);
                    }
                    video = ui.selectable_label(false, &t.open_video).clicked();
                });
            if r.response.labelled_by(id).clicked() {
                self.look();
            }
        });
        if let Some(s) = new {
            self.start(s);
        }
        if video {
            self.choose_video();
        }
    }

    fn form(&mut self, ui: &mut egui::Ui) {
        let t = texts();
        let locked = self.recording.is_some() || self.camera_running();
        let f = &mut self.form;
        row(ui, &t.columns, |ui, label| {
            ui.spacing_mut().slider_width = ui.available_width() - 58.0;
            ui.add(egui::Slider::new(&mut f.cols, 40..=240).show_value(false))
                .labelled_by(label);
            let field = egui::DragValue::new(&mut f.cols)
                .range(40..=240)
                .update_while_editing(false);
            ui.add_sized([50.0, 24.0], field)
                .labelled_by(label)
                .on_hover_text(&t.columns_hint);
        });
        let names = [
            &t.cs_standard,
            &t.cs_detailed,
            &t.cs_blocks,
            &t.cs_binary,
            &t.cs_own,
        ];
        combo(ui, &t.charset, &names, &mut f.charset);
        if f.charset == CHARSETS.len() {
            row(ui, &t.cs_own, |ui, label| {
                ui.add(egui::TextEdit::singleline(&mut f.own).desired_width(f32::INFINITY))
                    .labelled_by(label);
            });
        }
        let names = [&t.c_original, &t.c_bw, &t.c_green, &t.c_amber, &t.c_own];
        combo(ui, &t.color, &names, &mut f.color);
        if f.color == names.len() - 1 {
            row(ui, &t.shade, |ui, _| {
                ui.color_edit_button_srgb(&mut f.custom)
            });
        }
        let mut bg = usize::from(f.light);
        combo(ui, &t.background, &[&t.black, &t.white], &mut bg);
        f.light = bg == 1;
        for (name, value) in [
            (&t.brightness, &mut f.brightness),
            (&t.contrast, &mut f.contrast),
        ] {
            row(ui, name, |ui, label| {
                ui.spacing_mut().slider_width = ui.available_width();
                let slider = egui::Slider::new(value, -100..=100).show_value(false);
                let r = ui.add(slider).labelled_by(label);
                if r.on_hover_text(&t.reset_hint).double_clicked() {
                    *value = 0;
                }
            });
        }
        // Receivers cannot handle a size that changes while they are running
        ui.add_enabled_ui(!locked, |ui| {
            combo(ui, &t.size, &SIZES.map(|s| s.0), &mut f.size);
        });
        ui.add_space(4.0);
        ui.checkbox(&mut self.mirror, &t.mirror);
        ui.checkbox(&mut f.auto, &t.auto);
        ui.checkbox(&mut f.invert, &t.invert);
        ui.checkbox(&mut self.original, &t.show_original);
        ui.add_space(4.0);
        if ui.button(&t.reset).clicked() {
            self.form = Form {
                custom: f.custom,
                size: f.size,
                ..Form::default()
            };
        }
        // Below the other button, so that one does not move under the mouse
        let add = self.menu.is_some() && ui.button(&t.menu_add).clicked();
        self.apply();
        if add && let Some(menu) = self.menu.take() {
            match menu.add() {
                Ok(()) => self.say(&texts().menu_added, None),
                Err(e) => self.dialog = Some(Dialog::Error(format!("{}\n\n{e}", t.err_save))),
            }
        }
    }

    fn output(&mut self, ui: &mut egui::Ui) {
        let t = texts();
        let wide = ui.available_width();
        let button = |text: &str, color| {
            let text = RichText::new(text).strong().color(Color32::WHITE);
            egui::Button::new(text).fill(color)
        };
        if self.camera_running() {
            if ui
                .add_sized([wide, 40.0], button(&t.cam_off, RED))
                .clicked()
            {
                self.stop_camera();
            }
        } else if ui
            .add_sized([wide, 40.0], button(&t.cam_on, GREEN))
            .clicked()
        {
            self.start_camera();
        }
        let half = [(wide - 8.0) / 2.0, 30.0];
        ui.horizontal(|ui| {
            if ui.add_sized(half, egui::Button::new(&t.photo)).clicked() {
                self.take_photo();
            }
            if self.recording.is_some() {
                if ui.add_sized(half, button(&t.record_stop, RED)).clicked() {
                    self.stop_recording();
                }
            } else {
                let text = if self.saving { &t.saving } else { &t.record };
                ui.add_enabled_ui(!self.saving, |ui| {
                    if ui.add_sized(half, egui::Button::new(text)).clicked() {
                        self.start_recording();
                    }
                });
            }
        });
        ui.horizontal(|ui| {
            if ui
                .add_sized(half, egui::Button::new(&t.copy_text))
                .clicked()
                && let Some(f) = &self.shown
            {
                self.ctx
                    .copy_text(convert::text(&f.cells, &f.settings, f.levels));
                self.say(&t.copied, None);
            }
            if ui
                .add_sized(half, egui::Button::new(&t.fullscreen))
                .clicked()
            {
                self.toggle_fullscreen();
            }
        });
    }

    fn side(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        language(ui);
        self.source(ui);
        ui.separator();
        // Fixed places, so nothing moves away from the mouse when a message appears
        let wide = ui.available_width();
        let form = (ui.available_height() - 186.0).max(60.0);
        let down = Layout::top_down(Align::Min);
        ui.allocate_ui_with_layout(vec2(wide, form), down, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| self.form(ui));
        });
        let up = Layout::bottom_up(Align::Min);
        ui.allocate_ui_with_layout(vec2(wide, 44.0), up, |ui| {
            ui.set_min_height(44.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            self.message(ui);
        });
        self.output(ui);
    }

    fn message(&mut self, ui: &mut egui::Ui) {
        if self
            .status
            .as_ref()
            .is_some_and(|s| s.2.elapsed() > Duration::from_secs(12))
        {
            self.status = None;
        }
        if let Some((text, file, _)) = &self.status {
            // From bottom to top
            if let Some(f) = file
                && ui.link(&texts().open).clicked()
            {
                show_file(f);
            }
            ui.add(egui::Label::new(text).wrap());
        }
    }

    fn dialogs(&mut self) {
        let Some(dialog) = &self.dialog else { return };
        let t = texts();
        let mut close = false;
        let mut set_up = false;
        let modal = egui::Modal::new(egui::Id::unique("dialog")).show(&self.ctx, |ui| {
            ui.set_max_width(440.0);
            match dialog {
                Dialog::Error(text) => {
                    ui.label(text);
                    ui.add_space(10.0);
                    close = ui.button("OK").clicked();
                }
                Dialog::SetUp => {
                    let (text, ok) = if cfg!(target_os = "linux") {
                        (&t.setup_text, &t.setup_ok)
                    } else {
                        (&t.obs_text, &t.obs_open)
                    };
                    ui.label(text);
                    ui.add_space(10.0);
                    ui.add_enabled_ui(!self.setting_up, |ui| {
                        ui.horizontal(|ui| {
                            set_up = ui.button(ok).clicked();
                            close = ui.button(&t.cancel).clicked();
                        });
                    });
                }
            }
        });
        if set_up {
            self.setting_up = true;
            self.background(|| Msg::SetUp(device::set_up()));
        } else if close || (modal.should_close() && !self.setting_up) {
            self.dialog = None;
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, _: &egui::Context, _: &mut eframe::Frame) {
        self.update();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        if self.fullscreen {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| self.preview(ui));
        } else {
            egui::Panel::right("side")
                .exact_size(385.0)
                .resizable(false)
                .show(ui, |ui| self.side(ui));
            egui::CentralPanel::default().show(ui, |ui| self.preview(ui));
        }
        self.dialogs();
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.engine = None;
        for sink in [&self.shared.camera, &self.shared.recording] {
            // Finish the recording properly before the program ends
            let sink = sink.lock().unwrap().take();
            _ = sink.map(Sink::close);
        }
        #[cfg(target_os = "linux")]
        {
            self.listener = None;
        }
    }
}

fn language(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        globe(ui).on_hover_text(&texts().language);
        let mut index = lang::current();
        let r = egui::ComboBox::from_id_salt("language")
            .width(ui.available_width())
            .height(520.0)
            .selected_text(LANGUAGES[index].1)
            .show_ui(ui, |ui| {
                for (i, l) in LANGUAGES.iter().enumerate() {
                    ui.selectable_value(&mut index, i, l.1);
                }
            });
        r.response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &texts().language)
        });
        if index != lang::current() {
            lang::set(index);
            lang::save();
        }
    });
}

/// Unused file name with date and time
fn new_file(ext: &str) -> PathBuf {
    let dir = user_dir(ext == "mp4");
    let [year, month, day, hour, minute, second] = system::now();
    let name = format!("{NAME}_{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}");
    (1..)
        .map(|n| match n {
            1 => dir.join(format!("{name}.{ext}")),
            _ => dir.join(format!("{name}_{n}.{ext}")),
        })
        .find(|p| !p.exists())
        .expect("some name is free")
}

/// Settings row with a label column of fixed width, long labels wrap
fn row<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui, egui::Id) -> R) -> R {
    ui.horizontal(|ui| {
        let size = vec2(130.0, 24.0);
        let layout = Layout::left_to_right(Align::Center);
        let label = ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.set_width(size.x);
            ui.add(egui::Label::new(label).wrap()).id
        });
        add(ui, label.inner)
    })
    .inner
}

fn combo(ui: &mut egui::Ui, label: &str, names: &[impl AsRef<str>], i: &mut usize) {
    row(ui, label, |ui, id| {
        egui::ComboBox::from_id_salt(id)
            .width(ui.available_width())
            .selected_text(names[*i].as_ref())
            .show_ui(ui, |ui| {
                for (n, name) in names.iter().enumerate() {
                    ui.selectable_value(i, n, name.as_ref());
                }
            })
            .response
            .labelled_by(id);
    });
}

/// The interface font has no emoji, so the globe is drawn
fn globe(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
    let line = egui::Stroke::new(1.3, ui.visuals().text_color());
    let (c, r) = (rect.center(), 8.0);
    let paint = ui.painter();
    paint.circle_stroke(c, r, line);
    paint.add(egui::epaint::EllipseShape::stroke(
        c,
        vec2(r * 0.45, r),
        line,
    ));
    paint.hline(c.x - r..=c.x + r, c.y, line);
    response
}

#[cfg(target_os = "linux")]
fn wayland_display(cc: &eframe::CreationContext) -> Option<*mut std::ffi::c_void> {
    use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    match cc.display_handle().ok()?.as_raw() {
        RawDisplayHandle::Wayland(h) => Some(h.display.as_ptr()),
        _ => None,
    }
}

fn style(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| {
        for font in s.text_styles.values_mut() {
            font.size *= 1.12;
        }
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.interact_size.y = 24.0;
        s.visuals.selection.bg_fill = Color32::from_rgb(0, 150, 70);
        s.visuals.selection.stroke.color = Color32::WHITE;
        s.visuals.slider_trailing_fill = true;
        s.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, Color32::from_gray(110));
    });
}

pub fn run(file: Option<PathBuf>) -> Result<(), String> {
    lang::load();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/asciiris.png"));
    let viewport = egui::ViewportBuilder::default()
        .with_title(NAME)
        .with_app_id("asciiris")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([800.0, 600.0])
        .with_icon(icon.unwrap_or_default());
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        NAME,
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc, file)))),
    )
    .map_err(|e| format!("The window cannot be opened: {e}"))
}

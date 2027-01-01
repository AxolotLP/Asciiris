//! Operates the real interface without a window. Needs FFmpeg.
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use asciiris::gui::App;
use asciiris::lang::{self, LANGUAGES, texts};
use asciiris::system::user_dir;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

fn wait(h: &mut Harness<App>, what: &str, mut done: impl FnMut(&mut Harness<App>) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        h.step();
        if done(h) {
            return;
        }
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn spin(h: &mut Harness<App>, secs: f32) {
    let end = Instant::now() + Duration::from_secs_f32(secs);
    wait(h, "spin", |_| Instant::now() >= end);
}

fn shot(h: &mut Harness<App>, name: &str) {
    if let Some(dir) = std::env::var_os("SHOTS") {
        let path = Path::new(&dir).join(name);
        h.render().unwrap().save(path).unwrap();
    }
}

fn click(h: &mut Harness<App>, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn files(dir: &Path, ext: &str) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == ext))
        .collect()
}

/// One test for everything, because language and environment belong to the whole process
#[test]
fn everything() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    // Keeps recordings and settings out of the real home folder
    let dirs = "XDG_PICTURES_DIR=\"$HOME/\"\nXDG_VIDEOS_DIR=\"$HOME/\"\n";
    std::fs::write(dir.join("user-dirs.dirs"), dirs).unwrap();
    // SAFETY: the only test in this process, no other threads are running yet
    unsafe {
        std::env::set_var("HOME", dir);
        std::env::set_var("XDG_CONFIG_HOME", dir);
    }
    // On Windows and macOS these are the real folders, so only new files count
    let (pictures, videos) = (user_dir(false), user_dir(true));
    let before = [files(&pictures, "png"), files(&videos, "mp4")].concat();
    assert!(before.is_empty(), "run this test with empty folders");
    let video = dir.join("clip.mkv");
    let ok = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i"])
        .args(["color=red:s=320x240:r=25:d=0.5"])
        .arg(&video)
        .status();
    assert!(ok.unwrap().success());

    let mut h = Harness::builder()
        .with_size([1280.0, 800.0])
        .build_eframe(|cc| App::new(cc, None));
    h.state_mut().start(asciiris::video::Source::Test);
    wait(&mut h, "test picture", |h| {
        h.query_by_label(&texts().starting).is_none()
    });
    spin(&mut h, 0.5);
    shot(&mut h, "test.png");

    // Every language fits into the window
    for (i, l) in LANGUAGES.iter().enumerate() {
        lang::set(i);
        h.run_steps(4);
        let t = texts();
        for text in [
            &t.source,
            &t.mirror,
            &t.show_original,
            &t.reset,
            &t.cam_on,
            &t.photo,
            &t.record,
            &t.copy_text,
            &t.fullscreen,
        ] {
            let r = h.get_by_label(text).rect();
            assert!(
                r.right() <= 1276.0 && r.bottom() <= 800.0,
                "{} {text} {r:?}",
                l.0
            );
        }
        shot(&mut h, &format!("lang_{}.png", l.0));
    }
    lang::set(0);
    h.run_steps(2);

    // Photo and recording
    click(&mut h, &texts().photo);
    wait(&mut h, "photo", |h| {
        h.query_by_label_contains("Saved:").is_some()
    });
    let photo = files(&pictures, "png").remove(0);
    assert_eq!(image::image_dimensions(photo).unwrap(), (1280, 720));
    click(&mut h, &texts().record);
    spin(&mut h, 2.0);
    shot(&mut h, "recording.png");
    click(&mut h, &texts().record_stop);
    wait(&mut h, "recording", |h| {
        h.query_by_label(&texts().saving).is_none()
    });
    let probe = Command::new("ffmpeg")
        .args(["-hide_banner", "-i"])
        .arg(files(&videos, "mp4").remove(0))
        .output()
        .unwrap();
    let probe = String::from_utf8(probe.stderr).unwrap();
    assert!(probe.contains(" 1280x720"), "{probe}");
    let length = probe.split_once("Duration: 00:00:").expect(&probe).1;
    let length: f32 = length[..5].parse().unwrap();
    assert!((1.6..2.6).contains(&length), "{length}");

    // A short video keeps running in a loop
    h.state_mut().start(asciiris::video::Source::Video(video));
    wait(&mut h, "video", |h| {
        h.query_by_label(&texts().starting).is_none()
    });
    spin(&mut h, 1.5);
    assert!(h.query_by_label_contains(&texts().retry).is_none());
    shot(&mut h, "video.png");

    // Without the module the app explains what is missing
    if asciiris::device::virtual_camera().is_none() {
        click(&mut h, &texts().cam_on);
        let t = texts();
        let ok = if cfg!(target_os = "linux") {
            &t.setup_ok
        } else {
            &t.obs_open
        };
        h.get_by_label(ok);
        shot(&mut h, "setup.png");
        click(&mut h, &texts().cancel);
        assert!(h.query_by_label(ok).is_none());
    }
}

#[test]
#[ignore = "only creates the picture for the README"]
fn readme() {
    let mut h = Harness::builder()
        .with_size([1280.0, 800.0])
        .with_pixels_per_point(1.5)
        .build_eframe(|cc| App::new(cc, None));
    h.state_mut().start(asciiris::video::Source::Test);
    spin(&mut h, 1.6);
    shot(&mut h, "screenshot.png");
}

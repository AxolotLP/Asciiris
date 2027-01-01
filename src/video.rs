//! Live picture: reads a source, turns it into ASCII and passes it on. Cameras and videos go through FFmpeg.
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::axolotl;
use crate::convert::{self, Levels, Rgb, Settings};
#[cfg(target_os = "linux")]
use crate::device::Announcement;
use crate::device::Device;
#[cfg(not(target_os = "linux"))]
use crate::feed::Feed;
use crate::system;

/// Size at which sources are read; the character grid is coarser anyway
const W: usize = 640;
const H: usize = 360;
const FPS: &str = "30";

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Test,
    Camera(PathBuf),
    Video(PathBuf),
}

pub struct Frame {
    pub original: Rgb,
    pub ascii: Arc<Rgb>,
    pub cells: Rgb,
    pub settings: Settings,
    pub levels: Levels,
}

#[derive(Default)]
pub struct Shared {
    pub settings: Mutex<Settings>,
    pub mirror: AtomicBool,
    pub latest: Mutex<Option<Arc<Frame>>>,
    pub error: Mutex<Option<String>>,
    /// Virtual camera
    pub camera: Mutex<Option<Sink>>,
    pub recording: Mutex<Option<Sink>>,
}

fn ffmpeg() -> Command {
    let mut cmd = system::ffmpeg();
    cmd.args(["-nostdin", "-hide_banner", "-v", "error"]);
    cmd
}

/// Collects error messages so FFmpeg never hangs on a full pipe
fn collect(mut err: ChildStderr) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        _ = err.read_to_end(&mut buf);
        let text = String::from_utf8_lossy(&buf);
        let line = text.lines().rev().find(|l| !l.trim().is_empty());
        line.unwrap_or_default().trim().to_owned()
    })
}

/// A running source, stops when dropped
pub struct Engine {
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    thread: Option<JoinHandle<()>>,
}

struct Worker {
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    notify: Box<dyn Fn() + Send>,
    levels: Option<Levels>,
}

impl Engine {
    pub fn start(source: Source, shared: Arc<Shared>, notify: impl Fn() + Send + 'static) -> Self {
        *shared.latest.lock().unwrap() = None;
        *shared.error.lock().unwrap() = None;
        let (stop, child) = (Arc::<AtomicBool>::default(), Arc::default());
        let mut w = Worker {
            shared,
            stop: Arc::clone(&stop),
            child: Arc::clone(&child),
            notify: Box::new(notify),
            levels: None,
        };
        let thread = std::thread::spawn(move || {
            let error = match source {
                Source::Test => w.test(),
                Source::Camera(p) => w.camera(&p),
                Source::Video(p) => w.video(&p),
            };
            if !w.stop.load(Relaxed) {
                *w.shared.error.lock().unwrap() = error.err();
                (w.notify)();
            }
        });
        Self {
            stop,
            child,
            thread: Some(thread),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(c) = &mut *self.child.lock().unwrap() {
            _ = c.kill();
        }
        if let Some(t) = self.thread.take() {
            _ = t.join();
        }
    }
}

impl Worker {
    fn test(&mut self) -> Result<(), String> {
        let start = Instant::now();
        let mut next = start;
        while !self.stop.load(Relaxed) {
            self.frame(axolotl::draw(W, H, start.elapsed().as_secs_f32()));
            next = (next + Duration::from_micros(33_333)).max(Instant::now());
            std::thread::sleep(next - Instant::now());
        }
        Ok(())
    }

    fn camera(&mut self, path: &Path) -> Result<(), String> {
        let mut error = String::new();
        // Most cameras only reach a high frame rate with MJPEG, but not all of them offer it
        let size = ["-framerate", FPS, "-video_size", "1280x720"];
        let (system, mjpeg): (_, &[&str]) = if cfg!(windows) {
            ("dshow", &["-vcodec", "mjpeg"])
        } else if cfg!(target_os = "macos") {
            ("avfoundation", &[])
        } else {
            ("v4l2", &["-input_format", "mjpeg"])
        };
        let last: &[&str] = if cfg!(windows) { &[] } else { &size[..2] };
        for options in [&[mjpeg, &size].concat()[..], &size, last] {
            let mut cmd = ffmpeg();
            cmd.args(["-fflags", "nobuffer", "-f", system])
                .args(options)
                .arg("-i")
                .arg(path);
            match self.read(cmd) {
                Err((false, e)) => error = e,
                Err((true, e)) => return Err(e),
                Ok(()) => return Ok(()),
            }
        }
        Err(error)
    }

    fn video(&mut self, path: &Path) -> Result<(), String> {
        let mut cmd = ffmpeg();
        cmd.args(["-re", "-stream_loop", "-1"]);
        system::input(&mut cmd, path);
        self.read(cmd).map_err(|e| e.1)
    }

    /// Reads until the end. The error also tells whether there was a picture before
    fn read(&mut self, mut cmd: Command) -> Result<(), (bool, String)> {
        let filter = format!(
            "fps={FPS},scale=iw*sar:ih,\
             scale={W}:{H}:force_original_aspect_ratio=increase:flags=area,crop={W}:{H}"
        );
        let mut child = cmd
            .args(["-map", "0:v:0", "-vf", &filter])
            .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| (true, format!("FFmpeg: {e}")))?;
        let mut out = child.stdout.take().expect("stdout is piped");
        let errors = collect(child.stderr.take().expect("stderr is piped"));
        *self.child.lock().unwrap() = Some(child);
        let mut any = false;
        while !self.stop.load(Relaxed) {
            let mut data = vec![0; W * H * 3];
            if out.read_exact(&mut data).is_err() {
                break;
            }
            any = true;
            self.frame(Rgb { w: W, h: H, data });
        }
        drop(out);
        if let Some(mut c) = self.child.lock().unwrap().take() {
            _ = c.kill();
            _ = c.wait();
        }
        let text = errors.join().unwrap_or_default();
        if self.stop.load(Relaxed) {
            Ok(())
        } else {
            Err((any, text))
        }
    }

    fn frame(&mut self, mut original: Rgb) {
        let settings = self.shared.settings.lock().unwrap().clone();
        if self.shared.mirror.load(Relaxed) {
            convert::mirror(&mut original);
        }
        let cells = convert::cells(&original, &settings);
        let new = convert::find_levels(&cells, &settings);
        let levels = if settings.auto {
            convert::smooth_levels(self.levels, new)
        } else {
            new
        };
        self.levels = Some(levels);
        let ascii = Arc::new(convert::render(&cells, &settings, levels));
        for sink in [&self.shared.camera, &self.shared.recording] {
            if let Some(s) = &*sink.lock().unwrap() {
                s.push(&ascii);
            }
        }
        *self.shared.latest.lock().unwrap() = Some(Arc::new(Frame {
            original,
            ascii,
            cells,
            settings,
            levels,
        }));
        (self.notify)();
    }
}

/// Receives the finished pictures
pub struct Sink {
    frames: Option<SyncSender<Arc<Rgb>>>,
    thread: JoinHandle<Result<(), String>>,
    size: (usize, usize),
    #[cfg(target_os = "linux")]
    announcement: Option<Announcement>,
}

impl Sink {
    #[cfg(target_os = "linux")]
    pub fn camera(device: &Device, size: (usize, usize)) -> Result<Self, String> {
        let mut cmd = Self::input(size, &["-framerate", FPS]);
        cmd.args(["-f", "v4l2", "-pix_fmt", "yuv420p"])
            .arg(&device.path);
        let mut sink = Self::start(cmd, size)?;
        sink.announcement = Some(Announcement::start(device));
        Ok(sink)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn camera(_: &Device, size: (usize, usize)) -> Result<Self, String> {
        let mut feed = Feed::open(size)?;
        let (tx, rx) = sync_channel::<Arc<Rgb>>(2);
        let thread = std::thread::spawn(move || rx.iter().try_for_each(|f| feed.push(&f)));
        Ok(Self {
            frames: Some(tx),
            thread,
            size,
        })
    }

    pub fn recording(path: &Path, size: (usize, usize)) -> Result<Self, String> {
        // Real time stamps, so skipped pictures do not make the video run faster
        let mut cmd = Self::input(size, &["-use_wallclock_as_timestamps", "1"]);
        cmd.args(["-fps_mode", "cfr", "-r", FPS, "-c:v", "libx264"])
            .args(["-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p"])
            .args(["-movflags", "+faststart", "-n"])
            .arg(path);
        Self::start(cmd, size)
    }

    fn input(size: (usize, usize), args: &[&str]) -> Command {
        // -nostdin only concerns the keyboard, pictures still arrive through the pipe
        let mut cmd = ffmpeg();
        cmd.args(args)
            .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-video_size"])
            .arg(format!("{}x{}", size.0, size.1))
            .args(["-i", "pipe:0"]);
        cmd
    }

    fn start(mut cmd: Command, size: (usize, usize)) -> Result<Self, String> {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("FFmpeg: {e}"))?;
        let mut input = child.stdin.take().expect("stdin is piped");
        let errors = collect(child.stderr.take().expect("stderr is piped"));
        let (tx, rx) = sync_channel::<Arc<Rgb>>(2);
        let thread = std::thread::spawn(move || {
            for frame in rx {
                if input.write_all(&frame.data).is_err() {
                    break;
                }
            }
            drop(input);
            let ok = child.wait().is_ok_and(|s| s.success());
            let text = errors.join().unwrap_or_default();
            if ok { Ok(()) } else { Err(text) }
        });
        Ok(Self {
            frames: Some(tx),
            thread,
            size,
            #[cfg(target_os = "linux")]
            announcement: None,
        })
    }

    /// Never waits: a receiver that is too slow misses pictures
    fn push(&self, frame: &Arc<Rgb>) {
        if let Some(tx) = &self.frames
            && (frame.w, frame.h) == self.size
        {
            _ = tx.try_send(Arc::clone(frame));
        }
    }

    /// The receiver has given up by itself
    pub fn failed(&self) -> bool {
        self.thread.is_finished()
    }

    /// Waits until everything has been written
    pub fn close(mut self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            self.announcement = None;
        }
        self.frames = None;
        self.thread.join().unwrap_or_else(|_| Err(String::new()))
    }
}

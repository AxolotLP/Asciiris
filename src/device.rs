//! Finds cameras and virtual cameras (Video4Linux).
use std::fs::OpenOptions;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

/// Name of the virtual camera shown in other programs
pub const LABEL: &str = "Asciiris";

/// struct `v4l2_capability` from linux/videodev2.h
#[repr(C)]
struct Capability {
    driver: [u8; 16],
    card: [u8; 32],
    bus: [u8; 32],
    version: u32,
    capabilities: u32,
    device_caps: u32,
    reserved: [u32; 3],
}
/// `VIDIOC_QUERYCAP`: _IOR('V', 0, struct `v4l2_capability`)
const QUERYCAP: u64 = 0x8068_5600;
const CAPTURE: u32 = 0x1 | 0x1000;
const OUTPUT: u32 = 0x2;

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub path: PathBuf,
    pub name: String,
    pub capture: bool,
    pub output: bool,
    pub loopback: bool,
}

fn text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_owned()
}

fn query(path: &Path) -> Option<Device> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    // SAFETY: all zeros is a valid value for this struct of integers
    let mut cap: Capability = unsafe { std::mem::zeroed() };
    // SAFETY: the request number belongs to this struct and the file is open
    if unsafe { libc::ioctl(file.as_raw_fd(), QUERYCAP as _, &raw mut cap) } != 0 {
        return None;
    }
    Some(Device {
        path: path.to_owned(),
        name: text(&cap.card),
        capture: cap.device_caps & CAPTURE != 0,
        output: cap.device_caps & OUTPUT != 0,
        loopback: text(&cap.driver) == "v4l2 loopback",
    })
}

/// Paths of all video devices, without opening them
pub fn paths() -> Vec<PathBuf> {
    let mut list: Vec<(u32, PathBuf)> = std::fs::read_dir("/dev")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let number = e.file_name().to_str()?.strip_prefix("video")?.parse();
            Some((number.ok()?, e.path()))
        })
        .collect();
    list.sort();
    list.into_iter().map(|e| e.1).collect()
}

fn all() -> impl Iterator<Item = Device> {
    paths().into_iter().filter_map(|p| query(&p))
}

/// Everything that delivers a picture, except our own virtual camera
pub fn cameras() -> Vec<Device> {
    all()
        .filter(|d| d.capture && !(d.loopback && d.name == LABEL))
        .collect()
}

/// Virtual camera we can write to, preferably our own
pub fn virtual_camera() -> Option<Device> {
    let mut list: Vec<Device> = all().filter(|d| d.loopback && d.output).collect();
    list.sort_by_key(|d| d.name != LABEL);
    list.into_iter().next()
}

/// Loads the kernel module, the system asks for the administrator password.
/// Ok(false) = the user declined
pub fn set_up() -> Result<bool, String> {
    let out = Command::new("pkexec")
        .args(["modprobe", "v4l2loopback", "exclusive_caps=1"])
        .arg(format!("card_label={LABEL}"))
        .output()
        .map_err(|e| format!("pkexec: {e}"))?;
    match out.status.code() {
        Some(0) => {}
        Some(126) => return Ok(false),
        _ => return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()),
    }
    // It takes a moment until the device exists and may be used
    for _ in 0..30 {
        if virtual_camera().is_some_and(|d| OpenOptions::new().write(true).open(d.path).is_ok()) {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("v4l2loopback: no usable device".into())
}

/// Makes the virtual camera known to `PipeWire` until dropped.
///
/// `PipeWire` only looks at a device when it appears. At that time nobody is sending pictures yet, so it does not
/// recognize a camera, and programs that ask `PipeWire` (Discord for example) would never see it.
pub struct Announcement {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Announcement {
    pub fn start(device: &Device) -> Self {
        let (stop, stopped) = channel();
        let path = device.path.clone();
        let name: String = device
            .name
            .chars()
            .filter(|c| !"\"\\".contains(*c))
            .collect();
        let thread = std::thread::spawn(move || {
            // The device only becomes a camera with the first picture
            while !query(&path).is_some_and(|d| d.capture) {
                match stopped.recv_timeout(Duration::from_millis(100)) {
                    Err(RecvTimeoutError::Timeout) => {}
                    _ => return,
                }
            }
            let command = format!(
                "create-node adapter {{ factory.name=api.v4l2.source api.v4l2.path=\"{}\" \
                 media.class=Video/Source media.role=Camera \
                 node.name=asciiris node.description=\"{name}\" }}\n",
                path.display()
            );
            // Without PipeWire programs use the device directly, then nothing is missing
            let Ok(mut child) = Command::new("pw-cli")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            else {
                return;
            };
            // The camera exists for as long as pw-cli is running, and that is as long as its input stays open
            let mut input = child.stdin.take().expect("stdin is piped");
            if input.write_all(command.as_bytes()).is_ok() {
                _ = stopped.recv();
            }
            drop(input);
            _ = child.kill();
            _ = child.wait();
        });
        Self {
            stop: Some(stop),
            thread: Some(thread),
        }
    }
}

impl Drop for Announcement {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(t) = self.thread.take() {
            _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_kernel_header() {
        assert_eq!(size_of::<Capability>(), 104);
        assert_eq!(QUERYCAP >> 16 & 0x3fff, 104);
        assert_eq!(text(b"HD Cam\0\0x"), "HD Cam");
        assert!(query(Path::new("/dev/null")).is_none());
    }

    /// Needs a virtual camera that is sending pictures, and `PipeWire`
    #[test]
    #[ignore = "needs the kernel module"]
    fn pipewire_knows_the_camera() {
        let known = || {
            let out = Command::new("pw-cli")
                .args(["ls", "Node"])
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).contains("node.name = \"asciiris\"")
        };
        let device = all().find(|d| d.loopback && d.capture).unwrap();
        assert!(!known());
        let a = Announcement::start(&device);
        std::thread::sleep(Duration::from_secs(1));
        assert!(known());
        drop(a);
        std::thread::sleep(Duration::from_millis(500));
        assert!(!known());
    }
}

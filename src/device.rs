//! Finds cameras and virtual cameras (Video4Linux).
use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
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
}

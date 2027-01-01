//! Finds cameras on macOS. FFmpeg lists them, so the names are exactly the ones it accepts.
//! The virtual camera is the one of OBS Studio: an own driver would have to be signed by Microsoft or Apple.
use std::path::PathBuf;

use crate::system;

const OBS: &str = "OBS Virtual Camera";

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    /// What FFmpeg calls it
    pub path: PathBuf,
    pub name: String,
}

/// Cheap signs of cameras being plugged in, there are none here
pub fn paths() -> Vec<PathBuf> {
    Vec::new()
}

/// Every camera except the virtual one we write to. Takes a moment
pub fn cameras() -> Vec<Device> {
    let mut cmd = system::ffmpeg();
    cmd.args(["-nostdin", "-hide_banner", "-list_devices", "true", "-f"]);
    cmd.args(["avfoundation", "-i", ""]);
    let Ok(out) = cmd.output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stderr);
    let mut list = avfoundation(&text);
    list.retain(|d| d.name != OBS);
    list
}

/// `[AVFoundation indev @ 0x…] [0] Name` between two headings
fn avfoundation(text: &str) -> Vec<Device> {
    text.lines()
        .skip_while(|l| !l.contains("AVFoundation video devices:"))
        .skip(1)
        .take_while(|l| !l.contains("AVFoundation audio devices:"))
        .filter_map(|l| {
            let (number, name) = l.split_once("] [")?.1.split_once("] ")?;
            number.parse::<u32>().ok()?;
            Some(Device {
                path: format!("{number}:none").into(),
                name: name.trim().to_owned(),
            })
        })
        .filter(|d| !d.name.starts_with("Capture screen"))
        .collect()
}

pub fn virtual_camera() -> Option<Device> {
    crate::feed::exists().then(|| Device {
        path: PathBuf::new(),
        name: OBS.into(),
    })
}

/// Shows where to get OBS Studio
pub fn set_up() {
    system::show_file("https://obsproject.com/download".as_ref());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avfoundation_list() {
        let list = avfoundation(
            "[AVFoundation indev @ 0x1] AVFoundation video devices:\n\
             [AVFoundation indev @ 0x1] [0] FaceTime HD Camera\n\
             [AVFoundation indev @ 0x1] [1] Capture screen 0\n\
             [AVFoundation indev @ 0x1] AVFoundation audio devices:\n\
             [AVFoundation indev @ 0x1] [0] MacBook Pro Microphone\n",
        );
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "FaceTime HD Camera");
        assert_eq!(list[0].path.to_str(), Some("0:none"));
    }
}

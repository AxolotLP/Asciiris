//! Finds cameras on Windows. FFmpeg lists them, so the names are exactly the ones it accepts.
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
    cmd.args(["dshow", "-i", "dummy"]);
    let Ok(out) = cmd.output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stderr);
    let mut list = directshow(&text);
    list.retain(|d| d.name != OBS);
    list
}

/// `[in#0 @ 0…] "Name" (video)`, followed by `Alternative name "@device_…"`
fn directshow(text: &str) -> Vec<Device> {
    let mut list: Vec<Device> = Vec::new();
    let mut video = false;
    for line in text.lines() {
        let Some((_, rest)) = line.split_once('"') else {
            continue;
        };
        let Some((name, kind)) = rest.rsplit_once('"') else {
            continue;
        };
        if line.contains("Alternative name \"@device_") {
            // Unlike the name it is unique, also with two cameras of the same kind
            if video && let Some(d) = list.last_mut() {
                d.path = format!("video={name}").into();
            }
        } else {
            // Virtual cameras may not tell their kind
            video = kind.contains("video") || kind.contains("none");
            if video {
                list.push(Device {
                    path: format!("video={name}").into(),
                    name: name.to_owned(),
                });
            }
        }
    }
    list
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
    fn directshow_list() {
        let list = directshow(
            "[in#0 @ 0001] \"HD \"Pro\" Webcam\" (video)\n\
             [in#0 @ 0001]   Alternative name \"@device_pnp_\\\\?\\usb#1\"\n\
             [in#0 @ 0001] \"Microphone (HD)\" (audio)\n\
             [in#0 @ 0001]   Alternative name \"@device_cm_{33}\"\n\
             [in#0 @ 0001] \"Some Virtual Camera\" (none)\n\
             Error opening input file dummy.",
        );
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "HD \"Pro\" Webcam");
        assert_eq!(
            list[0].path.to_str(),
            Some("video=@device_pnp_\\\\?\\usb#1")
        );
        assert_eq!(list[1].path.to_str(), Some("video=Some Virtual Camera"));
    }
}

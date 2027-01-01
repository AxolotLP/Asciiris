//! Everything that works differently on Linux, Windows and macOS.
use std::path::{Path, PathBuf};
use std::process::Command;

/// File formats FFmpeg may read. Playlists and scripts are missing on purpose:
/// a prepared "video" could otherwise make FFmpeg open other files or connect to the internet.
const FORMATS: &str = "matroska,mov,avi,mpeg,mpegts,mpegvideo,h264,hevc,m4v,asf,flv,ogg,gif,apng,mxf,dv,\
                       nut,ivf,obu,wtv,rm,image2,png_pipe,jpeg_pipe,webp_pipe,bmp_pipe,tiff_pipe,\
                       jpegxl_pipe,jpegxl_anim,j2k_pipe,qoi_pipe,psd_pipe,exr_pipe,dds_pipe,hdr_pipe";

/// A program without a black console window popping up on Windows
fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// FFmpeg next to the program, otherwise the one of the system
pub fn ffmpeg() -> Command {
    let name = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
    let next_to_us = || {
        let path = std::env::current_exe().ok()?.parent()?.join(&name);
        path.is_file().then_some(path)
    };
    let exe = std::env::var_os("ASCII_FFMPEG")
        .map(PathBuf::from)
        .or_else(next_to_us);
    quiet(exe.unwrap_or_else(|| name.into()))
}

/// Adds a file of the user as input
pub fn input<'a>(cmd: &'a mut Command, path: &Path) -> &'a mut Command {
    // With the prefix, no file name can be mistaken for an address or an option
    let mut name = std::ffi::OsString::from("file:");
    name.push(path);
    cmd.args(["-protocol_whitelist", "file", "-format_whitelist", FORMATS])
        .arg("-i")
        .arg(name)
}

/// Opens a file with the program the user has chosen for it
pub fn show_file(path: &Path) {
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "xdg-open"
    };
    if let Ok(mut c) = Command::new(program).arg(path).spawn() {
        std::thread::spawn(move || c.wait());
    }
}

/// Windows gives programs with a window no console. Use the one we were started from, if any
pub fn use_console() {
    #[cfg(windows)]
    // SAFETY: no pointers involved, failing is fine
    unsafe {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Last message when there is no window to show it in
pub fn fatal(text: &str) {
    eprintln!("Error: {text}");
    #[cfg(not(target_os = "linux"))]
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(env!("CARGO_PKG_NAME"))
        .set_description(text)
        .show();
}

/// The user's folder for videos or pictures
pub fn user_dir(videos: bool) -> PathBuf {
    let dir = if videos {
        dirs::video_dir()
    } else {
        dirs::picture_dir()
    };
    dir.filter(|p| p.is_dir())
        .or_else(std::env::home_dir)
        .unwrap_or_default()
}

/// Year, month, day, hour, minute and second on the user's clock
pub fn now() -> [i32; 6] {
    #[cfg(unix)]
    // SAFETY: localtime_r only writes to the given struct, all zeros is valid for it
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&raw const now, &raw mut t);
        [
            t.tm_year + 1900,
            t.tm_mon + 1,
            t.tm_mday,
            t.tm_hour,
            t.tm_min,
            t.tm_sec,
        ]
    }
    #[cfg(windows)]
    // SAFETY: GetLocalTime only writes to the given struct, all zeros is valid for it
    unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&raw mut t);
        [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond].map(i32::from)
    }
}

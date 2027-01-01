// No console window on Windows
#![windows_subsystem = "windows"]
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "\
Asciiris shows your webcam as live ASCII.

Usage:
  Asciiris          start with the first camera
  Asciiris VIDEO    start with a video instead

Options:
  -h, --help        this help
  -V, --version     version";

fn main() -> ExitCode {
    asciiris::system::use_console();
    let arg = std::env::args_os().nth(1);
    match arg.as_ref().and_then(|a| a.to_str()) {
        Some("-h" | "--help") => println!("{HELP}"),
        Some("-V" | "--version") => println!("Asciiris {}", env!("CARGO_PKG_VERSION")),
        Some(a) if a.starts_with('-') => {
            eprintln!("Error: Unknown option: {a}");
            return ExitCode::FAILURE;
        }
        _ => {
            if let Err(e) = asciiris::gui::run(arg.map(PathBuf::from)) {
                asciiris::system::fatal(&e);
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

#![cfg_attr(windows, windows_subsystem = "windows")]
//! Orion: a taskbar replacement for Windows 11. Windows only.

#[cfg(windows)]
mod app;

fn main() {
    #[cfg(windows)]
    app::run();
    #[cfg(not(windows))]
    eprintln!("Orion only runs on Windows.");
}

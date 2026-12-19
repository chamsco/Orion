//! Win32 / WinRT code. Every function here is plain and synchronous; threads
//! and UI wiring live in the app crate.
pub mod ai;
pub mod apps;
pub mod audio;
pub mod brightness;
pub mod calendar;
pub mod game;
pub mod glass;
pub mod helper;
pub mod hotkeys;
pub mod keys;
pub mod launcher;
pub mod media;
pub mod mediakeys;
pub mod monitors;
pub mod notify;
pub mod overlay;
pub mod perf;
pub mod power;
pub mod procmem;
pub mod qs;
pub mod shell;
pub mod speech;
pub mod stash;
pub mod sysinfo;
pub mod taskbar;
pub mod thumbs;
pub mod tray;
pub mod lyrics;
pub mod update;
pub mod user;
pub mod wallpaper;
pub mod weather;
pub mod winkey;

use windows::Win32::Foundation::HWND;

/// Raw handle as an integer so it can cross thread boundaries and be stored in
/// UI state without `Send` problems.
pub type RawHwnd = isize;

pub(crate) fn hwnd(h: RawHwnd) -> HWND {
    HWND(h as *mut core::ffi::c_void)
}

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Opt the process into per-monitor-v2 DPI so every rectangle we handle is in
/// physical pixels. Call once, before any window exists.
pub fn init_dpi_awareness() {
    use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    // Fails harmlessly if already set (e.g. by the manifest or winit).
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// True if no other process holds `name` (e.g. "Local\\OrionShell"). The
/// mutex is kept for the life of the process.
pub fn single_instance(name: &str) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    let n = wide(name);
    unsafe {
        match CreateMutexW(None, false, PCWSTR(n.as_ptr())) {
            // The handle is never closed, so the mutex lives as long as we do.
            Ok(_h) => GetLastError() != ERROR_ALREADY_EXISTS,
            Err(_) => true,
        }
    }
}

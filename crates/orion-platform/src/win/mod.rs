//! Win32 / WinRT code. Every function here is plain and synchronous; threads
//! and UI wiring live in the app crate.
pub mod apps;
pub mod game;
pub mod media;
pub mod monitors;
pub mod overlay;
pub mod power;
pub mod shell;
pub mod sysinfo;
pub mod taskbar;
pub mod wallpaper;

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

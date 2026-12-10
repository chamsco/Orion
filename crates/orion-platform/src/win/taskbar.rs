//! Hide and restore the Windows taskbar. Safety rule: the marker file is
//! written before anything is changed, and `restore` works with or without it.
use super::wide;
use crate::state::{self, TaskbarMarker};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, IsWindowVisible, ShowWindow, SW_HIDE, SW_SHOWNA};

fn tray_windows() -> Vec<HWND> {
    let primary = wide("Shell_TrayWnd");
    let secondary = wide("Shell_SecondaryTrayWnd");
    let mut v = Vec::new();
    unsafe {
        if let Ok(h) = FindWindowW(PCWSTR(primary.as_ptr()), PCWSTR::null()) {
            v.push(h);
        }
        let mut prev: Option<HWND> = None;
        while let Ok(h) = FindWindowExW(None, prev, PCWSTR(secondary.as_ptr()), PCWSTR::null()) {
            v.push(h);
            prev = Some(h);
        }
    }
    v
}

fn appbar_state() -> Option<(HWND, u32)> {
    let main = *tray_windows().first()?;
    let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: main, ..Default::default() };
    let st = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut abd) } as u32;
    Some((main, st))
}

fn set_autohide(on: bool) {
    if let Some((main, st)) = appbar_state() {
        let new = if on { st | ABS_AUTOHIDE } else { st & !ABS_AUTOHIDE };
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: main,
            lParam: LPARAM(new as isize),
            ..Default::default()
        };
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut abd) };
    }
}

/// Hide the taskbar on every monitor. Safe to call repeatedly.
pub fn hide() {
    // Keep the *original* autohide setting if a previous run never restored.
    let prev = state::read_marker().map(|m| m.prev_autohide).unwrap_or_else(|| {
        appbar_state().map(|(_, st)| st & ABS_AUTOHIDE != 0).unwrap_or(false)
    });
    if let Err(e) = state::write_marker(&TaskbarMarker { prev_autohide: prev, pid: std::process::id() }) {
        // Without the marker we cannot guarantee recovery: do not hide.
        tracing::error!("cannot write taskbar marker, not hiding taskbar: {e}");
        return;
    }
    set_autohide(true);
    enforce_hidden();
}

/// Re-hide anything Explorer brought back (restart, display change, update).
pub fn enforce_hidden() {
    for h in tray_windows() {
        unsafe {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}

/// Undo everything `hide` did. Idempotent; the guard calls it after every exit.
pub fn restore() {
    if let Some(m) = state::read_marker() {
        set_autohide(m.prev_autohide);
    }
    for h in tray_windows() {
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNA);
        }
    }
    state::clear_marker();
}

/// True if a previous run left the taskbar hidden.
pub fn needs_recovery() -> bool {
    state::read_marker().is_some()
}

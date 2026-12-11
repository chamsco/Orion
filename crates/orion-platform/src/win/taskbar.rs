//! Hide and restore the Windows taskbar so Orion replaces it.
//!
//! Three layers, because Explorer keeps trying to bring it back (auto-hide
//! slide-in, Win key, Start, display changes, Explorer restarts):
//! 1. auto-hide on, so the taskbar reserves no screen space;
//! 2. the tray windows hidden, and given an empty window region so even a
//!    shown taskbar draws nothing and takes no clicks;
//! 3. a WinEvent hook on Explorer's process that re-hides a tray window the
//!    moment it is shown, instead of up to a second later.
//!
//! Safety rule: the marker file is written before anything is changed, and
//! `restore` undoes all three with or without it (the guard calls it after
//! every exit).
use super::wide;
use crate::state::{self, TaskbarMarker};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, SetWindowRgn, HRGN, NULLREGION};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible, ShowWindow, CHILDID_SELF,
    EVENT_OBJECT_SHOW, OBJID_WINDOW, SW_HIDE, SW_SHOWNA, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

static ACTIVE: AtomicBool = AtomicBool::new(false);
static HOOK: AtomicIsize = AtomicIsize::new(0);

/// Explorer's taskbar windows, main one first. Orion's own tray host has the
/// same class name and is skipped.
fn tray_windows() -> Vec<HWND> {
    let primary = wide("Shell_TrayWnd");
    let secondary = wide("Shell_SecondaryTrayWnd");
    let me = std::process::id();
    let mut v = Vec::new();
    unsafe {
        let mut prev: Option<HWND> = None;
        while let Ok(h) = FindWindowExW(None, prev, PCWSTR(primary.as_ptr()), PCWSTR::null()) {
            prev = Some(h);
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != me {
                v.push(h);
                break;
            }
        }
        let mut prev: Option<HWND> = None;
        while let Ok(h) = FindWindowExW(None, prev, PCWSTR(secondary.as_ptr()), PCWSTR::null()) {
            v.push(h);
            prev = Some(h);
        }
    }
    v
}

fn is_tray(h: HWND) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    let name = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
    name == "Shell_TrayWnd" || name == "Shell_SecondaryTrayWnd"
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
        if new == st {
            return;
        }
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: main,
            lParam: LPARAM(new as isize),
            ..Default::default()
        };
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut abd) };
    }
}

/// Hide one tray window: empty region first (instant, no flash), then hide.
fn suppress(h: HWND) {
    unsafe {
        let probe = CreateRectRgn(0, 0, 0, 0);
        let kind = GetWindowRgn(h, probe);
        let _ = DeleteObject(probe.into());
        if kind != NULLREGION {
            let empty = CreateRectRgn(0, 0, 0, 0);
            if SetWindowRgn(h, Some(empty), true) == 0 {
                let _ = DeleteObject(empty.into());
            }
        }
        if IsWindowVisible(h).as_bool() {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

unsafe extern "system" fn on_show(_: HWINEVENTHOOK, _event: u32, h: HWND, id_object: i32, id_child: i32, _: u32, _: u32) {
    if !ACTIVE.load(Ordering::SeqCst) || id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
        return;
    }
    if is_tray(h) {
        suppress(h);
    }
}

/// (Re)install the show hook on Explorer's process. Must run on a thread
/// with a message loop (the UI thread). Call again after Explorer restarts.
fn install_hook() {
    uninstall_hook();
    let Some(main) = tray_windows().first().copied() else { return };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(main, Some(&mut pid)) };
    if pid == 0 {
        return;
    }
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(on_show),
            pid,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if hook.0.is_null() {
        tracing::warn!("taskbar show hook failed; falling back to the 1 s check");
    } else {
        HOOK.store(hook.0 as isize, Ordering::SeqCst);
        tracing::info!("taskbar show hook installed on explorer pid {pid}");
    }
}

fn uninstall_hook() {
    let h = HOOK.swap(0, Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = UnhookWinEvent(HWINEVENTHOOK(h as *mut _));
        }
    }
}

/// Hide the taskbar on every monitor. Safe to call repeatedly, and again
/// after Explorer restarts (it re-installs the hook for the new process).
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
    ACTIVE.store(true, Ordering::SeqCst);
    install_hook();
    enforce_hidden();
}

pub fn is_hidden() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// Re-hide anything Explorer brought back. Cheap when nothing changed.
pub fn enforce_hidden() {
    if !ACTIVE.load(Ordering::SeqCst) {
        return;
    }
    if HOOK.load(Ordering::SeqCst) == 0 {
        install_hook();
    }
    for h in tray_windows() {
        suppress(h);
    }
}

/// Undo everything `hide` did. Idempotent; the guard calls it after every exit.
pub fn restore() {
    ACTIVE.store(false, Ordering::SeqCst);
    uninstall_hook();
    let marker = state::read_marker();
    if let Some(m) = &marker {
        set_autohide(m.prev_autohide);
    }
    for h in tray_windows() {
        unsafe {
            // Only clear a region we set (an empty one), so tools that shape
            // the taskbar on purpose are left alone.
            let probe = CreateRectRgn(0, 0, 0, 0);
            let kind = GetWindowRgn(h, probe);
            let _ = DeleteObject(probe.into());
            if kind == NULLREGION {
                SetWindowRgn(h, None::<HRGN>, true);
            }
            let _ = ShowWindow(h, SW_SHOWNA);
        }
    }
    state::clear_marker();
}

/// True if a previous run left the taskbar hidden.
pub fn needs_recovery() -> bool {
    state::read_marker().is_some()
}

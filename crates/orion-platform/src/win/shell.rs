//! One invisible helper window per monitor. It owns the AppBar reservation
//! (so maximised windows start below the islands) and hears system events:
//! Explorer restart, display changes, fullscreen-app notifications.
use super::{hwnd, wide, RawHwnd};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABN_FULLSCREENAPP, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_APPBAR: u32 = WM_APP + 1;

/// Events set by the window procedure, drained by the UI thread.
/// FULLSCREEN_APP is informational only: the shell also raises it for our own
/// overlay, so game mode must not trust it.
pub static TASKBAR_CREATED: AtomicBool = AtomicBool::new(false);
pub static DISPLAY_CHANGED: AtomicBool = AtomicBool::new(false);
pub static FULLSCREEN_APP: AtomicBool = AtomicBool::new(false);
/// The desktop wallpaper changed (WM_SETTINGCHANGE with SPI_SETDESKWALLPAPER).
pub static WALLPAPER_CHANGED: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn wndproc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        // Not WM_SETTINGCHANGE: our own ABM_SETPOS changes the work area,
        // which broadcasts WM_SETTINGCHANGE; reacting to it looped forever
        // and made the desktop flash.
        WM_DISPLAYCHANGE | WM_DPICHANGED => DISPLAY_CHANGED.store(true, Ordering::SeqCst),
        // Only the wallpaper flavour of WM_SETTINGCHANGE, which our own
        // work-area changes never send.
        WM_SETTINGCHANGE if w.0 as u32 == SPI_SETDESKWALLPAPER.0 => WALLPAPER_CHANGED.store(true, Ordering::SeqCst),
        WM_APPBAR if w.0 as u32 == ABN_FULLSCREENAPP => FULLSCREEN_APP.store(l.0 != 0, Ordering::SeqCst),
        m if m != 0 && m == TASKBAR_CREATED_MSG.load(Ordering::SeqCst) => TASKBAR_CREATED.store(true, Ordering::SeqCst),
        _ => {}
    }
    unsafe { DefWindowProcW(h, msg, w, l) }
}

pub struct AppBar {
    h: HWND,
    registered: bool,
    last: Option<(i32, i32, i32, i32)>,
}

impl AppBar {
    /// Create the helper window. Must run on the thread that pumps messages
    /// (the UI thread), or the window procedure never runs.
    pub fn new() -> Option<Self> {
        let class = wide("OrionShellHelper");
        unsafe {
            let hi = GetModuleHandleW(PCWSTR::null()).ok()?;
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hi.into(),
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&wc); // 0 if it already exists: fine
            let tb = wide("TaskbarCreated");
            TASKBAR_CREATED_MSG.store(RegisterWindowMessageW(PCWSTR(tb.as_ptr())), Ordering::SeqCst);
            let h = CreateWindowExW(
                // Never shown and never topmost: it only owns the reservation,
                // so it cannot fight the islands or the taskbar for z-order.
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                PCWSTR(class.as_ptr()),
                PCWSTR(class.as_ptr()),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hi.into()),
                None,
            )
            .ok()?;
            Some(Self { h, registered: false, last: None })
        }
    }

    pub fn raw(&self) -> RawHwnd {
        self.h.0 as isize
    }

    /// Reserve `height_px` at the top of the monitor whose top-left is (x, y)
    /// and which is `width_px` wide. Call again after display changes.
    pub fn reserve_top(&mut self, x: i32, y: i32, width_px: i32, height_px: i32) {
        self.reserve_edge(x, y, width_px, height_px, false);
    }

    /// The same at the top or, with `bottom`, at the bottom edge: (x, y) is
    /// the top-left of the strip to keep clear.
    pub fn reserve_edge(&mut self, x: i32, y: i32, width_px: i32, height_px: i32, bottom: bool) {
        // Re-sending the same position makes Explorer re-layout every window
        // (visible flashing), so only talk to the shell when something changed.
        if self.registered && self.last == Some((x, y, width_px, height_px)) {
            return;
        }
        unsafe {
            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: self.h,
                uCallbackMessage: WM_APPBAR,
                ..Default::default()
            };
            if !self.registered {
                self.registered = SHAppBarMessage(ABM_NEW, &mut abd) != 0;
                if !self.registered {
                    tracing::warn!("ABM_NEW failed");
                    return;
                }
            }
            abd.uEdge = if bottom { ABE_BOTTOM } else { ABE_TOP };
            abd.rc = RECT { left: x, top: y, right: x + width_px, bottom: y + height_px };
            SHAppBarMessage(ABM_QUERYPOS, &mut abd);
            if bottom {
                abd.rc.top = abd.rc.bottom - height_px;
            } else {
                abd.rc.bottom = abd.rc.top + height_px;
            }
            SHAppBarMessage(ABM_SETPOS, &mut abd);
            self.last = Some((x, y, width_px, height_px));
        }
    }

    pub fn release(&mut self) {
        if self.registered {
            let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: self.h, ..Default::default() };
            unsafe { SHAppBarMessage(ABM_REMOVE, &mut abd) };
            self.registered = false;
            self.last = None;
        }
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        self.release();
        unsafe {
            let _ = DestroyWindow(hwnd(self.raw()));
        }
    }
}

/// Take-and-clear helper for the event flags.
pub fn take(flag: &AtomicBool) -> bool {
    flag.swap(false, Ordering::SeqCst)
}

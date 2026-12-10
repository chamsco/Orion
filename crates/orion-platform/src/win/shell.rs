//! One invisible helper window per monitor. It owns the AppBar reservation
//! (so maximised windows start below the islands) and hears system events:
//! Explorer restart, display changes, fullscreen-app notifications.
use super::{hwnd, wide, RawHwnd};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABN_FULLSCREENAPP, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_APPBAR: u32 = WM_APP + 1;

/// Events set by the window procedure, drained by the UI thread.
pub static TASKBAR_CREATED: AtomicBool = AtomicBool::new(false);
pub static DISPLAY_CHANGED: AtomicBool = AtomicBool::new(false);
pub static FULLSCREEN_APP: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn wndproc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => DISPLAY_CHANGED.store(true, Ordering::SeqCst),
        WM_APPBAR if w.0 as u32 == ABN_FULLSCREENAPP => FULLSCREEN_APP.store(l.0 != 0, Ordering::SeqCst),
        m if m != 0 && m == TASKBAR_CREATED_MSG.load(Ordering::SeqCst) => TASKBAR_CREATED.store(true, Ordering::SeqCst),
        _ => {}
    }
    unsafe { DefWindowProcW(h, msg, w, l) }
}

pub struct AppBar {
    h: HWND,
    registered: bool,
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
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST,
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
            let _ = SetLayeredWindowAttributes(h, Default::default(), 0, LWA_ALPHA);
            Some(Self { h, registered: false })
        }
    }

    pub fn raw(&self) -> RawHwnd {
        self.h.0 as isize
    }

    /// Reserve `height_px` at the top of the monitor whose top-left is (x, y)
    /// and which is `width_px` wide. Call again after display changes.
    pub fn reserve_top(&mut self, x: i32, y: i32, width_px: i32, height_px: i32) {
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
            abd.uEdge = ABE_TOP;
            abd.rc = RECT { left: x, top: y, right: x + width_px, bottom: y + height_px };
            SHAppBarMessage(ABM_QUERYPOS, &mut abd);
            abd.rc.bottom = abd.rc.top + height_px;
            SHAppBarMessage(ABM_SETPOS, &mut abd);
            let r = abd.rc;
            let _ = SetWindowPos(self.h, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    pub fn release(&mut self) {
        if self.registered {
            let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: self.h, ..Default::default() };
            unsafe { SHAppBarMessage(ABM_REMOVE, &mut abd) };
            self.registered = false;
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

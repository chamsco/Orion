//! Open top-level windows (for the apps island), switching, and exe icons.
use super::{game::exe_path_of_pid, hwnd, wide, RawHwnd};
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetDC, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, PartialEq)]
pub struct OpenApp {
    pub hwnd: RawHwnd,
    pub exe: String,
    pub title: String,
    pub minimized: bool,
}

/// One entry per executable (its first visible window), in z-order.
pub fn list_open() -> Vec<OpenApp> {
    let mut v: Vec<OpenApp> = Vec::new();
    for w in list_windows() {
        if !v.iter().any(|a| a.exe.eq_ignore_ascii_case(&w.exe)) {
            v.push(w);
        }
    }
    v
}

/// Every app window (the ones a taskbar would show), in z-order.
pub fn list_windows() -> Vec<OpenApp> {
    unsafe extern "system" fn cb(h: HWND, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<OpenApp>) };
        unsafe {
            if !IsWindowVisible(h).as_bool() || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.0.is_null()) {
                return true.into();
            }
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
                return true.into();
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
            if cloaked != 0 {
                return true.into();
            }
            let len = GetWindowTextLengthW(h);
            if len == 0 {
                return true.into();
            }
            let mut tb = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(h, &mut tb);
            let title = String::from_utf16_lossy(&tb[..n as usize]);
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == std::process::id() {
                return true.into();
            }
            if let Some(exe) = exe_path_of_pid(pid) {
                out.push(OpenApp { hwnd: h.0 as isize, exe, title, minimized: IsIconic(h).as_bool() });
            }
        }
        true.into()
    }
    let mut v: Vec<OpenApp> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

/// Bring a window to the front (restoring it if minimised). Windows limits
/// who may do this; the standard Alt-key nudge makes it work after a click on
/// our own overlay.
pub fn activate(h: RawHwnd) {
    // with the admin helper on, it does this: it can reach admin windows too
    if super::helper::connected() {
        super::helper::send(format!("focus {h}"));
        return;
    }
    activate_here(h);
}

pub(crate) fn activate_here(h: RawHwnd) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP, VK_MENU};
    let hw = hwnd(h);
    unsafe {
        if IsIconic(hw).as_bool() {
            let _ = ShowWindow(hw, SW_RESTORE);
        }
        if !SetForegroundWindow(hw).as_bool() {
            keybd_event(VK_MENU.0 as u8, 0, Default::default(), 0);
            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            let _ = SetForegroundWindow(hw);
        }
    }
}

/// Minimise a window (the taskbar's "click the active app" behaviour).
pub fn minimize(h: RawHwnd) {
    if super::helper::connected() {
        super::helper::send(format!("min {h}"));
        return;
    }
    minimize_here(h);
}

pub(crate) fn minimize_here(h: RawHwnd) {
    unsafe {
        let _ = ShowWindow(hwnd(h), SW_MINIMIZE);
    }
}

pub fn is_foreground(h: RawHwnd) -> bool {
    unsafe { GetForegroundWindow().0 as isize == h }
}

pub fn foreground() -> RawHwnd {
    unsafe { GetForegroundWindow().0 as isize }
}

/// A window brought forward for a look (hovering its card in the window
/// peek), and how to put it back.
pub struct Shown {
    h: RawHwnd,
    /// It was minimised: its placement, to minimise it again exactly.
    placement: Option<WINDOWPLACEMENT>,
    /// The window that was just above it, to restore the Z order.
    above: RawHwnd,
    /// Done by the admin helper, which keeps the rest.
    remote: bool,
}

/// Show a window in front of the others without activating it (no focus
/// change, no taskbar flash). Minimised windows are shown too, then
/// minimised again by `put_back`. Window animations are off meanwhile so it
/// just appears.
pub fn show_for_look(h: RawHwnd) -> Shown {
    if super::helper::connected() {
        super::helper::send(format!("look {h}"));
        return Shown { h, placement: None, above: 0, remote: true };
    }
    show_for_look_here(h)
}

pub(crate) fn show_for_look_here(h: RawHwnd) -> Shown {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
    let hw = hwnd(h);
    unsafe {
        let off = BOOL(1);
        let _ = DwmSetWindowAttribute(hw, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const _ as *const _, 4);
        let above = GetWindow(hw, GW_HWNDPREV).map(|a| a.0 as isize).unwrap_or(0);
        let mut placement = None;
        if IsIconic(hw).as_bool() {
            let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if GetWindowPlacement(hw, &mut wp).is_ok() {
                placement = Some(wp);
            }
            let _ = ShowWindow(hw, SW_SHOWNOACTIVATE);
        }
        // HWND_TOP alone is ignored for another program's window while it is
        // not in front; a round trip through the topmost band is not.
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        let _ = SetWindowPos(hw, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        let _ = SetWindowPos(hw, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
        let _ = SetWindowPos(hw, Some(HWND_TOP), 0, 0, 0, 0, flags);
        Shown { h, placement, above, remote: false }
    }
}

/// Undo `show_for_look`: minimise again, or slide back to its old place in
/// the Z order.
pub fn put_back(s: Shown) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
    if s.remote {
        super::helper::send(format!("back {}", s.h));
        return;
    }
    let hw = hwnd(s.h);
    unsafe {
        if let Some(mut wp) = s.placement {
            wp.showCmd = SW_SHOWMINNOACTIVE.0 as u32;
            let _ = SetWindowPlacement(hw, &wp);
        } else if s.above != 0 && IsWindow(Some(hwnd(s.above))).as_bool() {
            let _ = SetWindowPos(hw, Some(hwnd(s.above)), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        let on = BOOL(0);
        let _ = DwmSetWindowAttribute(hw, DWMWA_TRANSITIONS_FORCEDISABLED, &on as *const _ as *const _, 4);
    }
}

/// Keep a looked-at window where it is (the user clicked it): only turn its
/// animations back on.
pub fn keep(s: Shown) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
    if s.remote {
        super::helper::send(format!("keep {}", s.h));
        return;
    }
    unsafe {
        let on = BOOL(0);
        let _ = DwmSetWindowAttribute(hwnd(s.h), DWMWA_TRANSITIONS_FORCEDISABLED, &on as *const _ as *const _, 4);
    }
}

impl Shown {
    pub fn hwnd(&self) -> RawHwnd {
        self.h
    }
}

/// Open the Windows Start menu (Ctrl+Esc). Only ever called from a click on
/// the Start button; never while game mode hides the bar.
pub fn open_start() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP, VK_CONTROL, VK_ESCAPE};
    unsafe {
        keybd_event(VK_CONTROL.0 as u8, 0, Default::default(), 0);
        keybd_event(VK_ESCAPE.0 as u8, 0, Default::default(), 0);
        keybd_event(VK_ESCAPE.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        keybd_event(VK_CONTROL.0 as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

#[derive(Clone, Debug)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The executable's shell icon as RGBA8.
pub fn icon_rgba(exe: &str) -> Option<IconImage> {
    let path = wide(exe);
    unsafe {
        let mut info = SHFILEINFOW::default();
        let r = SHGetFileInfoW(
            PCWSTR(path.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if r == 0 || info.hIcon.is_invalid() {
            return None;
        }
        let out = hicon_rgba(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        out
    }
}

/// An icon handle's pixels as RGBA8 (the handle is left alone).
pub(crate) fn hicon_rgba(h: windows::Win32::UI::WindowsAndMessaging::HICON) -> Option<IconImage> {
    unsafe {
        let mut ii = ICONINFO::default();
        let got = GetIconInfo(h, &mut ii).is_ok();
        let mut out = None;
        if got && !ii.hbmColor.is_invalid() {
            let mut bm = BITMAP::default();
            GetObjectW(HGDIOBJ(ii.hbmColor.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
            let (w, h) = (bm.bmWidth, bm.bmHeight);
            if w > 0 && h > 0 {
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader = BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                };
                let mut px = vec![0u8; (w * h * 4) as usize];
                let screen = GetDC(None);
                let dc = CreateCompatibleDC(Some(screen));
                let lines = GetDIBits(dc, ii.hbmColor, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
                let _ = DeleteDC(dc);
                ReleaseDC(None, screen);
                if lines != 0 {
                    for p in px.chunks_exact_mut(4) {
                        p.swap(0, 2); // BGRA -> RGBA
                    }
                    // Icons without an alpha channel come back fully transparent.
                    if px.chunks_exact(4).all(|p| p[3] == 0) {
                        for p in px.chunks_exact_mut(4) {
                            p[3] = 255;
                        }
                    }
                    out = Some(IconImage { width: w as u32, height: h as u32, rgba: px });
                }
            }
        }
        if got {
            if !ii.hbmColor.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
            }
            if !ii.hbmMask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
            }
        }
        out
    }
}

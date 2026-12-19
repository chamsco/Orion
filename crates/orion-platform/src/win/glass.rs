//! Frosted glass: the Windows acrylic blur behind a window (the same blur
//! Start and the Windows taskbar use). It is drawn by the desktop compositor,
//! clipped to the window's region, so on the bar it only shows under the
//! islands and open panels. Also a thin click-through strip across the top
//! of the screen ("Behind the bar: Frosted glass").
use super::{hwnd, RawHwnd};
use std::sync::OnceLock;
use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::*;

#[repr(C)]
struct AccentPolicy {
    state: u32,
    flags: u32,
    /// ABGR
    color: u32,
    anim: u32,
}

#[repr(C)]
struct CompositionData {
    attrib: u32,
    data: *mut core::ffi::c_void,
    size: usize,
}

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

type SetWca = unsafe extern "system" fn(HWND, *mut CompositionData) -> i32;

fn set_wca() -> Option<SetWca> {
    static F: OnceLock<Option<usize>> = OnceLock::new();
    let p = *F.get_or_init(|| unsafe {
        let m = LoadLibraryW(w!("user32.dll")).ok()?;
        GetProcAddress(m, s!("SetWindowCompositionAttribute")).map(|f| f as usize)
    });
    p.map(|p| unsafe { std::mem::transmute::<usize, SetWca>(p) })
}

/// Turn the blur behind a window on (with a tint, 0xAARRGGBB) or off.
pub fn set(h: RawHwnd, on: bool, tint_argb: u32) {
    let Some(f) = set_wca() else { return };
    let (a, r, g, b) = (tint_argb >> 24, (tint_argb >> 16) & 255, (tint_argb >> 8) & 255, tint_argb & 255);
    let mut p = AccentPolicy {
        state: if on { ACCENT_ENABLE_ACRYLICBLURBEHIND } else { ACCENT_DISABLED },
        flags: 0,
        color: (a << 24) | (b << 16) | (g << 8) | r,
        anim: 0,
    };
    let mut d = CompositionData {
        attrib: WCA_ACCENT_POLICY,
        data: &mut p as *mut _ as *mut _,
        size: std::mem::size_of::<AccentPolicy>(),
    };
    unsafe {
        f(hwnd(h), &mut d);
    }
}

unsafe extern "system" fn strip_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    DefWindowProcW(h, m, wp, lp)
}

/// The frosted strip across the top of a monitor, under the islands.
pub struct Strip {
    h: RawHwnd,
    rect: (i32, i32, i32, i32),
    tint: u32,
}

impl Strip {
    pub fn new(x: i32, y: i32, w: i32, hgt: i32, tint_argb: u32) -> Option<Strip> {
        Self::make(x, y, w, hgt, tint_argb, true)
    }

    /// The blur under the islands and panels: a window as big as the bar,
    /// cut to the islands' shapes (`set_shape`), just under the bar. Not
    /// layered, so the blur follows the cut exactly.
    pub fn pane(x: i32, y: i32, w: i32, hgt: i32, tint_argb: u32) -> Option<Strip> {
        let s = Self::make(x, y, w, hgt, tint_argb, false)?;
        // nothing shows until the shape is set
        super::overlay::set_region(s.h, &[], 1.0);
        Some(s)
    }

    pub fn set_shape(&self, rects: &[orion_core::layout::HitRect], scale: f32) {
        super::overlay::set_region(self.h, rects, scale);
    }

    fn make(x: i32, y: i32, w: i32, hgt: i32, tint_argb: u32, layered: bool) -> Option<Strip> {
        unsafe {
            let inst = GetModuleHandleW(PCWSTR::null()).ok()?;
            let class = w!("OrionGlassStrip");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(strip_proc),
                hInstance: inst.into(),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc); // fails harmlessly when already registered
            let mut ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOPMOST;
            if layered {
                ex |= WS_EX_LAYERED;
            }
            let hw = CreateWindowExW(ex, class, w!(""), WS_POPUP, x, y, w, hgt, None, None, Some(inst.into()), None).ok()?;
            if layered {
                // fully opaque layer: the accent draws the blur, nothing else
                let _ = SetLayeredWindowAttributes(hw, windows::Win32::Foundation::COLORREF(0), 255, LWA_ALPHA);
            }
            let pref = DWMWCP_DONOTROUND;
            let _ = DwmSetWindowAttribute(hw, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, 4);
            let raw = hw.0 as RawHwnd;
            if !layered {
                super::overlay::set_region(raw, &[], 1.0);
            }
            set(raw, true, tint_argb);
            let _ = ShowWindow(hw, SW_SHOWNOACTIVATE);
            Some(Strip { h: raw, rect: (x, y, w, hgt), tint: tint_argb })
        }
    }

    /// Keep it in place, just under `above` (the bar), and retint it.
    pub fn update(&mut self, x: i32, y: i32, w: i32, hgt: i32, tint_argb: u32, above: Option<RawHwnd>) {
        if tint_argb != self.tint {
            self.tint = tint_argb;
            set(self.h, true, tint_argb);
        }
        let after = above.map(hwnd).unwrap_or(HWND_TOPMOST);
        // only move it when needed (this runs once a second)
        let mut flags = SWP_NOACTIVATE;
        if self.rect == (x, y, w, hgt) {
            flags |= SWP_NOMOVE | SWP_NOSIZE;
        }
        unsafe {
            let _ = SetWindowPos(hwnd(self.h), Some(after), x, y, w, hgt, flags);
        }
        self.rect = (x, y, w, hgt);
    }

    /// Move it to a new `y` (auto-hide sliding), keeping its size and tint.
    pub fn slide(&mut self, y: i32, above: Option<RawHwnd>) {
        let (x, _, w, hgt) = self.rect;
        let tint = self.tint;
        self.update(x, y, w, hgt, tint, above);
    }

    pub fn set_visible(&self, on: bool) {
        unsafe {
            let _ = ShowWindow(hwnd(self.h), if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(hwnd(self.h));
        }
    }
}

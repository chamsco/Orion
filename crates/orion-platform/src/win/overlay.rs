//! Turning a toolkit window into a shell overlay: topmost, no taskbar button,
//! never takes focus, and clickable only where the islands are.
use super::{hwnd, RawHwnd};
use orion_core::layout::HitRect;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Style the window as an overlay and place it over a whole monitor.
pub fn setup(h: RawHwnd, x: i32, y: i32, w: i32, hgt: i32) {
    let hw = hwnd(h);
    unsafe {
        let ex = GetWindowLongPtrW(hw, GWL_EXSTYLE) as u32;
        let ex = (ex | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) & !WS_EX_APPWINDOW.0;
        SetWindowLongPtrW(hw, GWL_EXSTYLE, ex as isize);
        let _ = SetWindowPos(hw, Some(HWND_TOPMOST), x, y, w, hgt, SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW);
    }
}

/// Keep the window on top and exactly where it belongs. Called ~1/s; does
/// nothing when all is well, so it never causes a repaint or z-order churn.
pub fn enforce(h: RawHwnd, x: i32, y: i32, w: i32, hgt: i32) {
    let hw = hwnd(h);
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(hw, &mut r);
        let moved = r.left != x || r.top != y || r.right - r.left != w || r.bottom - r.top != hgt;
        let topmost = GetWindowLongPtrW(hw, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        if moved {
            let _ = SetWindowPos(hw, Some(HWND_TOPMOST), x, y, w, hgt, SWP_NOACTIVATE);
        } else if !topmost {
            let _ = SetWindowPos(hw, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
        }
    }
}

/// A normal window that stays above other apps (the settings): topmost, no
/// taskbar button, brought to the front now.
pub fn float_on_top(h: RawHwnd) {
    let hw = hwnd(h);
    unsafe {
        let ex = GetWindowLongPtrW(hw, GWL_EXSTYLE) as u32;
        let want = (ex | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
        if want != ex {
            SetWindowLongPtrW(hw, GWL_EXSTYLE, want as isize);
        }
        let _ = SetWindowPos(hw, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
    }
    super::apps::activate(h);
}

/// Move to the top of the topmost windows (above Settings and the chat),
/// without taking focus.
pub fn raise(h: RawHwnd) {
    unsafe {
        let _ = SetWindowPos(hwnd(h), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
    }
}

pub fn is_topmost(h: RawHwnd) -> bool {
    unsafe { GetWindowLongPtrW(hwnd(h), GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

pub fn set_visible(h: RawHwnd, visible: bool) {
    unsafe {
        let _ = ShowWindow(hwnd(h), if visible { SW_SHOWNA } else { SW_HIDE });
    }
}

/// Cut the window to `regions` (logical rects with corner radius) so every
/// other pixel is click-through. `scale` converts logical to physical.
pub fn set_region(h: RawHwnd, regions: &[HitRect], scale: f32) {
    let hw = hwnd(h);
    unsafe {
        let base = CreateRectRgn(0, 0, 0, 0);
        for r in regions {
            let (l, t) = ((r.x * scale).floor() as i32, (r.y * scale).floor() as i32);
            let (rr, b) = (((r.x + r.w) * scale).ceil() as i32, ((r.y + r.h) * scale).ceil() as i32);
            let d = ((r.r * 2.0 * scale).round() as i32).max(1);
            let part = CreateRoundRectRgn(l, t, rr + 1, b + 1, d, d);
            let _ = CombineRgn(Some(base), Some(base), Some(part), RGN_OR);
            let _ = DeleteObject(part.into());
        }
        // On success the system owns `base`; do not delete it. No redraw
        // request: the content did not change, only what is clickable.
        if SetWindowRgn(hw, Some(base), false) == 0 {
            let _ = DeleteObject(base.into());
        }
    }
}

/// Let the overlay take keyboard focus (for Start's search box) or not.
/// Normally it never activates, so clicking the bar never steals focus.
pub fn set_activatable(h: RawHwnd, on: bool) {
    let hw = hwnd(h);
    unsafe {
        let ex = GetWindowLongPtrW(hw, GWL_EXSTYLE) as u32;
        let new = if on { ex & !WS_EX_NOACTIVATE.0 } else { ex | WS_EX_NOACTIVATE.0 };
        if new != ex {
            SetWindowLongPtrW(hw, GWL_EXSTYLE, new as isize);
        }
    }
}

/// Bring the overlay to the foreground so typing reaches it. Allowed right
/// after the user clicked it.
pub fn take_focus(h: RawHwnd) {
    super::apps::activate(h);
}

pub fn has_focus(h: RawHwnd) -> bool {
    unsafe { GetForegroundWindow().0 as isize == h }
}

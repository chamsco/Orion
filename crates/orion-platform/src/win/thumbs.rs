//! Live window previews drawn by the compositor (DWM thumbnails) into
//! rectangles of our overlay: the same mechanism the taskbar's own previews
//! use. Nothing is captured or copied; DWM composes the source window.
use super::{hwnd, RawHwnd};
use std::collections::HashMap;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};

#[derive(Default)]
pub struct Thumbs {
    live: HashMap<RawHwnd, (isize, (i32, i32, i32, i32))>,
}

impl Thumbs {
    /// Show exactly `wanted` (source window, destination rect in physical
    /// pixels of `dest`); thumbnails no longer wanted are removed.
    pub fn sync(&mut self, dest: RawHwnd, wanted: &[(RawHwnd, (i32, i32, i32, i32))]) {
        self.live.retain(|src, (id, _)| {
            let keep = wanted.iter().any(|(s, _)| s == src);
            if !keep {
                unsafe {
                    let _ = DwmUnregisterThumbnail(*id);
                }
            }
            keep
        });
        for &(src, rect) in wanted {
            let entry = match self.live.get(&src) {
                Some(&(_, r)) if r == rect => continue,
                Some(&(id, _)) => id,
                None => match unsafe { DwmRegisterThumbnail(hwnd(dest), hwnd(src)) } {
                    Ok(id) => id,
                    Err(_) => continue,
                },
            };
            // Fit the source inside the box, keeping its aspect ratio.
            let (x, y, w, h) = rect;
            let (mut dw, mut dh) = (w, h);
            if let Ok(sz) = unsafe { DwmQueryThumbnailSourceSize(entry) } {
                if sz.cx > 0 && sz.cy > 0 {
                    let s = (w as f32 / sz.cx as f32).min(h as f32 / sz.cy as f32);
                    dw = (sz.cx as f32 * s).round() as i32;
                    dh = (sz.cy as f32 * s).round() as i32;
                }
            }
            let (dx, dy) = (x + (w - dw) / 2, y + (h - dh) / 2);
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT { left: dx, top: dy, right: dx + dw, bottom: dy + dh },
                opacity: 255,
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
                ..Default::default()
            };
            unsafe {
                let _ = DwmUpdateThumbnailProperties(entry, &props);
            }
            self.live.insert(src, (entry, rect));
        }
    }

    pub fn clear(&mut self) {
        for (_, (id, _)) in self.live.drain() {
            unsafe {
                let _ = DwmUnregisterThumbnail(id);
            }
        }
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.clear();
    }
}

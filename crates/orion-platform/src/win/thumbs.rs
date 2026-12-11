//! Live window previews drawn by the compositor (DWM thumbnails) into
//! rectangles of our overlay: the same mechanism the taskbar's own previews
//! use. Nothing is captured or copied; DWM composes the source window.
use super::{hwnd, RawHwnd};
use std::collections::HashMap;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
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
                Some(&(id, _)) => id,
                None => match unsafe { DwmRegisterThumbnail(hwnd(dest), hwnd(src)) } {
                    Ok(id) => id,
                    Err(_) => continue,
                },
            };
            // The source's size changes when it is restored or resized (and
            // is tiny while minimised), so it is asked for on every pass and
            // the box is only re-sent when the fit changes.
            let (x, y, w, h) = rect;
            let Some(sz) = unsafe { DwmQueryThumbnailSourceSize(entry) }.ok().filter(|s| s.cx > 0 && s.cy > 0) else {
                // not known yet: keep it hidden rather than stretched
                let hide = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE, fVisible: false.into(), ..Default::default() };
                unsafe {
                    let _ = DwmUpdateThumbnailProperties(entry, &hide);
                }
                self.live.insert(src, (entry, (0, 0, 0, 0)));
                continue;
            };
            let key = (rect.0 ^ (sz.cx << 16), rect.1 ^ (sz.cy << 16), w, h);
            if self.live.get(&src).is_some_and(|&(_, k)| k == key) {
                continue;
            }
            // Fit the source inside the box, keeping its aspect ratio; never
            // larger than the box.
            let s = (w as f32 / sz.cx as f32).min(h as f32 / sz.cy as f32);
            let dw = ((sz.cx as f32 * s).round() as i32).clamp(1, w.max(1));
            let dh = ((sz.cy as f32 * s).round() as i32).clamp(1, h.max(1));
            let (dx, dy) = (x + (w - dw) / 2, y + (h - dh) / 2);
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT { left: dx, top: dy, right: dx + dw, bottom: dy + dh },
                rcSource: RECT { left: 0, top: 0, right: sz.cx, bottom: sz.cy },
                opacity: 255,
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
                ..Default::default()
            };
            unsafe {
                let _ = DwmUpdateThumbnailProperties(entry, &props);
            }
            self.live.insert(src, (entry, key));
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

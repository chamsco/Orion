//! Island geometry in logical (DPI-independent) pixels. The same numbers feed
//! the Slint UI and the window region that makes everything else click-through.

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
}

pub const MARGIN_TOP: f32 = 6.0;
pub const BAR_H: f32 = 36.0;
pub const MARGIN_SIDE: f32 = 8.0;
pub const GAP: f32 = 6.0;
/// Space the AppBar reserves at the top (islands plus breathing room).
pub const RESERVE_H: f32 = MARGIN_TOP + BAR_H + 6.0;

pub const APP_CELL: f32 = 34.0;
pub const APP_PAD: f32 = 6.0;
pub const STATUS_W: f32 = 168.0;
pub const PILL_W: f32 = 176.0;
pub const PILL_OPEN_W: f32 = 380.0;
pub const PILL_OPEN_H: f32 = 118.0;
pub const RADIUS_BAR: f32 = BAR_H / 2.0;
pub const RADIUS_OPEN: f32 = 28.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Layout {
    pub apps: Rect,
    pub status: Rect,
    pub pill: Rect,
    pub pill_open: Rect,
}

impl Layout {
    pub fn compute(screen_w: f32, app_count: usize) -> Self {
        let apps_w = if app_count == 0 {
            0.0
        } else {
            APP_PAD * 2.0 + APP_CELL * app_count as f32
        };
        // Never let the apps island run into the pill.
        let max_apps = ((screen_w - PILL_OPEN_W) / 2.0 - MARGIN_SIDE - GAP).max(0.0);
        let apps_w = apps_w.min(max_apps);
        let cx = screen_w / 2.0;
        Layout {
            apps: Rect { x: MARGIN_SIDE, y: MARGIN_TOP, w: apps_w, h: BAR_H },
            status: Rect { x: screen_w - MARGIN_SIDE - STATUS_W, y: MARGIN_TOP, w: STATUS_W, h: BAR_H },
            pill: Rect { x: cx - PILL_W / 2.0, y: MARGIN_TOP, w: PILL_W, h: BAR_H },
            pill_open: Rect { x: cx - PILL_OPEN_W / 2.0, y: MARGIN_TOP, w: PILL_OPEN_W, h: PILL_OPEN_H },
        }
    }

    /// Rectangles (with corner radius) that must receive mouse input.
    pub fn hit_regions(&self, pill_open: bool) -> Vec<(Rect, f32)> {
        let mut v = Vec::with_capacity(3);
        if !self.apps.is_empty() {
            v.push((self.apps, RADIUS_BAR));
        }
        v.push((self.status, RADIUS_BAR));
        if pill_open {
            v.push((self.pill_open, RADIUS_OPEN));
        } else {
            v.push((self.pill, RADIUS_BAR));
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_is_centred() {
        let l = Layout::compute(1920.0, 3);
        assert_eq!(l.pill.x + l.pill.w / 2.0, 960.0);
        assert_eq!(l.pill_open.x + l.pill_open.w / 2.0, 960.0);
    }

    #[test]
    fn apps_island_is_capped_and_never_overlaps_pill() {
        let l = Layout::compute(1280.0, 200);
        assert!(l.apps.x + l.apps.w + GAP <= l.pill_open.x + 0.001);
    }

    #[test]
    fn no_apps_means_no_island() {
        let l = Layout::compute(1920.0, 0);
        assert!(l.apps.is_empty());
        assert_eq!(l.hit_regions(false).len(), 2);
    }

    #[test]
    fn open_pill_replaces_collapsed_region() {
        let l = Layout::compute(1920.0, 2);
        let r = l.hit_regions(true);
        assert_eq!(r.last().unwrap().0, l.pill_open);
    }
}

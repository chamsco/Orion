//! Geometry shared by the UI and the window region. The Slint UI owns the
//! island layout (content decides widths) and reports each island's *target*
//! rectangle; this module turns those into the click-through region, growing
//! it before an animation starts and shrinking it only once it has settled.
use std::time::{Duration, Instant};

/// Top margin of the islands (logical px). Matches the reference bar.
pub const TOP: f32 = 8.0;
pub const ISLAND_H: f32 = 30.0;
pub const PILL_H: f32 = 36.0;
/// Strip reserved with the AppBar so maximised windows start below the bar.
pub const RESERVE_H: f32 = 46.0;
/// Height of the overlay window (logical px), enough for the open panel.
/// Deliberately NOT the whole monitor: a topmost window covering a monitor is
/// treated by Windows as a fullscreen app, which upsets the taskbar and game
/// detection. Small screens get less.
pub const OVERLAY_H: f32 = 720.0;

pub fn overlay_height(monitor_h_logical: f32) -> f32 {
    OVERLAY_H.min(monitor_h_logical - 80.0).max(300.0)
}
/// Longest island animation (bouncy springs ring for a while); the region
/// shrinks only after this.
pub const ANIM: Duration = Duration::from_millis(800);
/// Extra room while animating, for spring overshoot: a fixed margin plus a
/// share of the shape's size, since big panels overshoot further.
const ANIM_PAD: f32 = 14.0;
const ANIM_PAD_FRAC: f32 = 0.12;
/// Always-on padding so anti-aliased edges are not cut off by the region.
const AA_PAD: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HitRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Corner radius.
    pub r: f32,
}

impl HitRect {
    pub fn is_empty(&self) -> bool {
        self.w <= 0.5 || self.h <= 0.5
    }
    pub fn inflate(&self, d: f32) -> Self {
        HitRect { x: self.x - d, y: self.y - d, w: self.w + 2.0 * d, h: self.h + 2.0 * d, r: self.r + d }
    }
}

fn padded(rects: &[HitRect], pad: f32) -> Vec<HitRect> {
    rects.iter().filter(|r| !r.is_empty()).map(|r| r.inflate(pad)).collect()
}

fn padded_anim(rects: &[HitRect]) -> Vec<HitRect> {
    rects
        .iter()
        .filter(|r| !r.is_empty())
        .map(|r| {
            let (dx, dy) = (ANIM_PAD + r.w * ANIM_PAD_FRAC, ANIM_PAD + r.h * ANIM_PAD_FRAC);
            HitRect { x: r.x - dx, y: r.y - dy, w: r.w + 2.0 * dx, h: r.h + 2.0 * dy, r: r.r + ANIM_PAD }
        })
        .collect()
}

/// Decides which region to apply as island targets change.
#[derive(Debug, Default)]
pub struct RegionPlanner {
    target: Vec<HitRect>,
    settle_at: Option<Instant>,
}

impl RegionPlanner {
    /// Feed the current targets. Returns a region to apply when it changed.
    pub fn update(&mut self, targets: &[HitRect], now: Instant) -> Option<Vec<HitRect>> {
        if targets == self.target.as_slice() {
            return self.tick(now);
        }
        // Union of where things are and where they are going, so nothing is
        // clipped mid-animation.
        let mut region = padded_anim(&self.target);
        region.extend(padded_anim(targets));
        self.target = targets.to_vec();
        self.settle_at = Some(now + ANIM);
        Some(region)
    }

    /// Call regularly; returns the tight region once the animation is over.
    pub fn tick(&mut self, now: Instant) -> Option<Vec<HitRect>> {
        match self.settle_at {
            Some(t) if now >= t => {
                self.settle_at = None;
                Some(padded(&self.target, AA_PAD))
            }
            _ => None,
        }
    }

    /// Forget the state (e.g. after the window was re-created).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, w: f32) -> HitRect {
        HitRect { x, y: TOP, w, h: ISLAND_H, r: ISLAND_H / 2.0 }
    }

    #[test]
    fn grows_at_once_then_settles_tight() {
        let mut p = RegionPlanner::default();
        let t0 = Instant::now();
        let a = vec![r(100.0, 50.0)];
        let first = p.update(&a, t0).unwrap();
        assert_eq!(first.len(), 1);
        assert!(first[0].w > 50.0 + 2.0 * AA_PAD); // animation padding
        assert_eq!(p.update(&a, t0 + Duration::from_millis(10)), None);
        let settled = p.tick(t0 + ANIM).unwrap();
        assert_eq!(settled, vec![a[0].inflate(AA_PAD)]);
        assert_eq!(p.tick(t0 + ANIM * 2), None);
    }

    #[test]
    fn change_covers_old_and_new() {
        let mut p = RegionPlanner::default();
        let t0 = Instant::now();
        p.update(&[r(100.0, 50.0)], t0);
        let mid = p.update(&[r(300.0, 80.0)], t0 + ANIM).unwrap();
        assert_eq!(mid.len(), 2);
    }

    #[test]
    fn empty_rects_are_dropped() {
        let mut p = RegionPlanner::default();
        let t0 = Instant::now();
        let region = p.update(&[r(0.0, 0.0), r(10.0, 20.0)], t0).unwrap();
        assert_eq!(region.len(), 1);
    }
}

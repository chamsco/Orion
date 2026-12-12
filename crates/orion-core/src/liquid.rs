//! Liquid joins between two islands side by side, drawn as a picture so the
//! neck can be blurred for real (Slint cannot blur a shape).
//!
//! Charles's pick (join playground "D", 2026-12-12): the gooey shape and
//! motion (blur, then cut back to an edge, so the drops melt into the
//! island ends) with a soft blurred edge only where the islands meet.
//! Neck 38%, melt 8%, blur 1.7px.

/// Neck width relative to the drawn drop maths (Charles: 37-40%).
pub const NECK: f32 = 0.38;
/// How much the shapes melt together before the edge is cut (5-10%).
pub const MELT: f32 = 0.08;
/// Soft edge of the join, logical px.
pub const BLUR: f32 = 1.7;

/// One join, in logical px relative to the picture's top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Join {
    /// picture size
    pub w: f32,
    pub h: f32,
    /// the left island: right end, top, height
    pub a_end: f32,
    pub a_top: f32,
    pub a_h: f32,
    /// the right island: left end, top, height
    pub b_start: f32,
    pub b_top: f32,
    pub b_h: f32,
    /// the normal island height (neck sizes follow it)
    pub ih: f32,
    /// 0..1 how far the join has grown in
    pub pres: f32,
    /// further apart than this, no join
    pub reach: f32,
    /// device pixels per logical px
    pub scale: f32,
    /// how far into each island the soft edge reaches (px)
    pub fade: f32,
    /// island colour, and the shaded colour at the middle of the neck (RGBA)
    pub color: [u8; 4],
    pub shade: [u8; 4],
}

/// Premultiplied RGBA pixels, `w * h * 4` bytes. None: nothing to draw.
pub fn render(j: &Join) -> Option<(u32, u32, Vec<u8>)> {
    let gap = j.b_start - j.a_end;
    if j.pres <= 0.001 || gap >= j.reach || j.reach <= 0.0 || j.w < 1.0 || j.h < 1.0 {
        return None;
    }
    let s = j.scale.max(0.5);
    let (w, h) = ((j.w * s).ceil().max(1.0) as usize, (j.h * s).ceil().max(1.0) as usize);
    if w * h > 400_000 {
        return None;
    }

    // ---- shapes: both island ends and the two drops ----
    let m = (j.a_top + j.a_h / 2.0 + j.b_top + j.b_h / 2.0) / 2.0;
    let mut polys: Vec<Vec<(f32, f32)>> = Vec::with_capacity(4);
    polys.push(capsule_end(j.a_end, j.a_top, j.a_h, 1.0));
    polys.push(capsule_end(j.b_start, j.b_top, j.b_h, -1.0));
    let geo = Drop { x1: j.a_end, x2: j.b_start, ih: j.ih, reach: j.reach, pres: j.pres, cym: m };
    if let Some(p) = geo.path(j.a_top, j.a_h, 1.0) {
        polys.push(p);
    }
    if let Some(p) = geo.path(j.b_top, j.b_h, -1.0) {
        polys.push(p);
    }

    // ---- coverage: 4x4 samples per device pixel, union of all shapes ----
    const SS: usize = 4;
    let (sw, sh) = (w * SS, h * SS);
    let mut hit = vec![false; sw * sh];
    let k = s * SS as f32;
    let mut xs: Vec<f32> = Vec::with_capacity(64);
    for poly in &polys {
        for row in 0..sh {
            let y = (row as f32 + 0.5) / k;
            xs.clear();
            let n = poly.len();
            for i in 0..n {
                let (x0, y0) = poly[i];
                let (x1, y1) = poly[(i + 1) % n];
                if (y0 <= y) != (y1 <= y) {
                    xs.push(x0 + (y - y0) / (y1 - y0) * (x1 - x0));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            for pair in xs.chunks_exact(2) {
                let c0 = ((pair[0] * k - 0.5).ceil().max(0.0)) as usize;
                let c1 = ((pair[1] * k - 0.5).floor().min(sw as f32 - 1.0)) as isize;
                if c1 < c0 as isize {
                    continue;
                }
                for c in c0..=(c1 as usize) {
                    hit[row * sw + c] = true;
                }
            }
        }
    }
    let mut a = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut n = 0;
            for dy in 0..SS {
                let r = (y * SS + dy) * sw + x * SS;
                n += hit[r..r + SS].iter().filter(|b| **b).count();
            }
            a[y * w + x] = n as f32 / (SS * SS) as f32;
        }
    }

    // ---- goo: blur, cut back to an edge, then the soft blur ----
    let melt = (0.3 + MELT * (1.5 + 3.5 * j.pres)) * s;
    blur(&mut a, w, h, melt);
    for v in a.iter_mut() {
        *v = (16.0 * *v - 6.0).clamp(0.0, 1.0);
    }
    blur(&mut a, w, h, BLUR * s);

    // ---- only where the islands meet: fade out over 4px at both sides ----
    let l = j.a_end - j.fade.min(j.a_h / 2.0);
    let r = j.b_start + j.fade.min(j.b_h / 2.0);
    let fs = (j.fade / 3.0).clamp(1.0, 4.0);
    // the soft edge around the island ends grows in with the join
    let grow = smooth((j.pres / 0.25).min(1.0));
    let mid = (j.a_end + j.b_start) / 2.0;
    let mut out = vec![0u8; w * h * 4];
    for x in 0..w {
        let lx = (x as f32 + 0.5) / s;
        let side = phi((lx - l) / fs) * phi((r - lx) / fs) * grow;
        // shade: island colour at both ends, darker in the middle
        let t = if lx <= j.a_end || lx >= j.b_start {
            0.0
        } else if lx < mid {
            (lx - j.a_end) / (mid - j.a_end).max(0.01)
        } else {
            (j.b_start - lx) / (j.b_start - mid).max(0.01)
        };
        let col: [f32; 4] = std::array::from_fn(|i| j.color[i] as f32 + (j.shade[i] as f32 - j.color[i] as f32) * t);
        for y in 0..h {
            let al = a[y * w + x] * side * col[3] / 255.0;
            let o = (y * w + x) * 4;
            out[o] = (col[0] * al).round() as u8;
            out[o + 1] = (col[1] * al).round() as u8;
            out[o + 2] = (col[2] * al).round() as u8;
            out[o + 3] = (255.0 * al).round() as u8;
        }
    }
    Some((w as u32, h as u32, out))
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// normal cumulative distribution (soft step)
fn phi(x: f32) -> f32 {
    // Abramowitz-Stegun style logistic approximation, plenty for a fade
    1.0 / (1.0 + (-1.702 * x).exp())
}

/// The round end of an island (side 1: its right end at `e`; -1: left end),
/// plus a stretch of its body behind it, as a polygon.
fn capsule_end(e: f32, top: f32, h: f32, side: f32) -> Vec<(f32, f32)> {
    let rr = h / 2.0;
    let (cx, cy) = (e - side * rr, top + rr);
    let mut p = Vec::with_capacity(40);
    p.push((cx - side * 400.0, top));
    for i in 0..=32 {
        let t = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 32.0;
        p.push((cx + side * rr * t.cos(), cy + rr * t.sin()));
    }
    p.push((cx - side * 400.0, top + h));
    p
}

/// One island's drop (the same maths as the drawn join in bar.slint, with
/// the neck at `NECK`).
struct Drop {
    x1: f32,
    x2: f32,
    ih: f32,
    reach: f32,
    pres: f32,
    cym: f32,
}

impl Drop {
    fn path(&self, ot: f32, oh: f32, side: f32) -> Option<Vec<(f32, f32)>> {
        let gap = self.x2 - self.x1;
        let pres = self.pres;
        let c = 1.0 - gap.max(0.0) / self.reach;
        let hf = self.ih / 2.0 * (0.09 + 0.16 * c * c) * NECK;
        let rr = oh / 2.0;
        let ocy = ot + rr;
        let e = if side > 0.0 { self.x1 } else { self.x2 };
        let ccx = e - side * rr;
        let th = (14.0 + 46.0 * pres).to_radians();
        let px = ccx + side * rr * th.cos();
        let pyt = ocy - rr * th.sin();
        let pyb = ocy + rr * th.sin();
        let (tx, ty) = (side * th.sin(), th.cos());
        let tip = e + side * (gap / 2.0 * pres + if pres > 0.98 { hf + 1.0 } else { 0.0 });
        let len = (tip - px).abs();
        let hh = (hf * (0.6 + 0.4 * pres)).min(rr * th.sin() * 0.9) + 0.3;
        if hh <= 0.0 {
            return None;
        }
        let cy = ocy + (self.cym - ocy) * pres;
        let (k1, b) = (len * 0.35, len * 0.3);
        let mut p = Vec::with_capacity(64);
        cubic(&mut p, (px, pyt), (px + tx * k1, pyt + ty * k1), (tip - side * b, cy - hh), (tip, cy - hh));
        // the round tip, bulging outwards
        for i in 1..=12 {
            let t = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 12.0;
            p.push((tip + side * hh * t.cos(), cy + hh * t.sin()));
        }
        cubic(&mut p, (tip, cy + hh), (tip - side * b, cy + hh), (px + tx * k1, pyb - ty * k1), (px, pyb));
        p.push((ccx, ocy));
        Some(p)
    }
}

fn cubic(out: &mut Vec<(f32, f32)>, a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)) {
    for i in 0..=16 {
        let t = i as f32 / 16.0;
        let u = 1.0 - t;
        let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        out.push((w0 * a.0 + w1 * b.0 + w2 * c.0 + w3 * d.0, w0 * a.1 + w1 * b.1 + w2 * c.1 + w3 * d.1));
    }
}

/// Separable gaussian blur in place (sigma in pixels).
fn blur(a: &mut [f32], w: usize, h: usize, sigma: f32) {
    if sigma < 0.05 {
        return;
    }
    let r = (sigma * 3.0).ceil() as isize;
    let k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = k.iter().sum();
    let k: Vec<f32> = k.iter().map(|v| v / sum).collect();
    let mut tmp = vec![0f32; a.len()];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (i, kv) in k.iter().enumerate() {
                let xx = x as isize + i as isize - r;
                if xx >= 0 && (xx as usize) < w {
                    acc += a[y * w + xx as usize] * kv;
                }
            }
            tmp[y * w + x] = acc;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (i, kv) in k.iter().enumerate() {
                let yy = y as isize + i as isize - r;
                if yy >= 0 && (yy as usize) < h {
                    acc += tmp[yy as usize * w + x] * kv;
                }
            }
            a[y * w + x] = acc;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join(gap: f32, pres: f32) -> Join {
        Join {
            w: 60.0 + gap,
            h: 52.0,
            a_end: 23.0,
            a_top: 11.0,
            a_h: 30.0,
            b_start: 23.0 + gap,
            b_top: 8.0,
            b_h: 36.0,
            ih: 30.0,
            pres,
            reach: 26.0,
            scale: 1.0,
            fade: 15.0,
            color: [40, 30, 50, 255],
            shade: [25, 18, 32, 255],
        }
    }

    #[test]
    fn nothing_when_apart_or_not_grown() {
        assert!(render(&join(30.0, 1.0)).is_none());
        assert!(render(&join(10.0, 0.0)).is_none());
    }

    #[test]
    fn grown_join_fills_the_gap_middle() {
        let (w, h, px) = render(&join(10.0, 1.0)).unwrap();
        // middle of the gap, at the centre line: covered
        let (x, y) = ((23 + 5) as usize, 27usize);
        assert!(px[(y * w as usize + x) * 4 + 3] > 120, "neck missing");
        // middle of the gap, near the top: see-through (slim neck)
        assert!(px[(12 * w as usize + x) * 4 + 3] < 40, "neck too thick");
        assert_eq!(px.len(), (w * h * 4) as usize);
    }
}


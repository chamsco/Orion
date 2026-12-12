//! Wallpaper colour. Pure maths on RGBA bytes so it is testable anywhere.

/// The plain average colour of RGBA pixels.
pub fn average(rgba: &[u8]) -> (u8, u8, u8) {
    let mut acc = [0u64; 3];
    let mut n = 0u64;
    for p in rgba.chunks_exact(4) {
        acc[0] += p[0] as u64;
        acc[1] += p[1] as u64;
        acc[2] += p[2] as u64;
        n += 1;
    }
    let n = n.max(1);
    ((acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8)
}

/// The wallpaper's main colour: the hue that covers the most area among
/// coloured pixels (not the single most saturated spot), averaged over its
/// neighbourhood. A mostly grey image returns a grey, which the theme turns
/// into neutral islands.
pub fn main_color(rgba: &[u8], width: u32, height: u32) -> (u8, u8, u8) {
    const BINS: usize = 24;
    let mut weight = [0f32; BINS];
    let mut sum = [[0f32; 3]; BINS];
    let mut grey = [0f32; 3];
    let mut n_grey = 0f32;
    let mut n_col = 0f32;
    let px = (width as usize) * (height as usize);
    let step = (px / 6144).max(1);
    let mut i = 0;
    while i < px && (i * 4 + 3) < rgba.len() {
        let (r, g, b) = (rgba[i * 4] as f32 / 255.0, rgba[i * 4 + 1] as f32 / 255.0, rgba[i * 4 + 2] as f32 / 255.0);
        i += step;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        if max < 0.08 || d < 0.04 {
            grey[0] += r;
            grey[1] += g;
            grey[2] += b;
            n_grey += 1.0;
            continue;
        }
        n_col += 1.0;
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        let bin = ((h / 6.0) * BINS as f32) as usize % BINS;
        // Area first; colourful pixels count a bit more than washed-out ones.
        let w = 0.4 + d;
        weight[bin] += w;
        sum[bin][0] += r * w;
        sum[bin][1] += g * w;
        sum[bin][2] += b * w;
    }
    let total = n_grey + n_col;
    if total == 0.0 {
        return (128, 128, 128);
    }
    // Under 12% coloured pixels: treat the wallpaper as grey.
    if n_col / total < 0.12 {
        let to8 = |v: f32| ((v / n_grey.max(1.0)) * 255.0) as u8;
        return (to8(grey[0]), to8(grey[1]), to8(grey[2]));
    }
    let score = |b: usize| weight[(b + BINS - 1) % BINS] * 0.5 + weight[b] + weight[(b + 1) % BINS] * 0.5;
    let best = (0..BINS).max_by(|&a, &b| score(a).total_cmp(&score(b))).unwrap_or(0);
    let mut w = 0.0;
    let mut c = [0f32; 3];
    for b in [(best + BINS - 1) % BINS, best, (best + 1) % BINS] {
        w += weight[b];
        for k in 0..3 {
            c[k] += sum[b][k];
        }
    }
    let to8 = |v: f32| ((v / w).clamp(0.0, 1.0) * 255.0) as u8;
    (to8(c[0]), to8(c[1]), to8(c[2]))
}

/// Accent for artwork glows: like `main_color`, lifted so it reads on dark.
pub fn accent_from_rgba(rgba: &[u8], width: u32, height: u32) -> (u8, u8, u8) {
    let (r, g, b) = main_color(rgba, width, height);
    let mut c = [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
    let lum = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    if lum < 0.6 {
        let t = (0.6 - lum) / (1.0 - lum);
        for v in &mut c {
            *v += (1.0 - *v) * t;
        }
    }
    ((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(r: u8, g: u8, b: u8) -> Vec<u8> {
        std::iter::repeat([r, g, b, 255]).take(64 * 64).flatten().collect()
    }

    #[test]
    fn red_wallpaper_gives_red() {
        let (r, g, b) = main_color(&solid(200, 20, 20), 64, 64);
        assert!(r > g && r > b, "{r} {g} {b}");
    }

    #[test]
    fn grey_wallpaper_is_grey() {
        let (r, g, b) = main_color(&solid(90, 90, 90), 64, 64);
        assert_eq!((r, g), (g, b));
    }

    #[test]
    fn area_beats_saturation() {
        // 80% pale blue sky, 20% vivid red: the main colour is blue.
        let mut px: Vec<u8> = Vec::new();
        for i in 0..(64 * 64) {
            px.extend_from_slice(if i % 5 == 0 { &[230, 10, 10, 255] } else { &[120, 160, 220, 255] });
        }
        let (r, _, b) = main_color(&px, 64, 64);
        assert!(b > r, "{r} {b}");
    }

    #[test]
    fn accent_is_lifted() {
        let (r, g, b) = accent_from_rgba(&solid(10, 20, 90), 64, 64);
        let lum = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
        assert!(lum > 120.0, "{lum}");
    }
}

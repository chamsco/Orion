//! Wallpaper accent colour. Pure maths on RGBA bytes so it is testable anywhere.

/// Pick a pleasant accent from an RGBA8 image: the hue bucket with the most
/// saturated, reasonably bright weight, lifted so it reads on a dark island.
pub fn accent_from_rgba(rgba: &[u8], width: u32, height: u32) -> (u8, u8, u8) {
    const BINS: usize = 12;
    let mut weight = [0f32; BINS];
    let mut sum = [[0f32; 3]; BINS];
    let px = (width as usize) * (height as usize);
    let step = (px / 4096).max(1);
    let mut i = 0;
    while i < px && (i * 4 + 3) < rgba.len() {
        let (r, g, b) = (rgba[i * 4] as f32 / 255.0, rgba[i * 4 + 1] as f32 / 255.0, rgba[i * 4 + 2] as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        if max > 0.15 && d > 0.05 {
            let s = d / max;
            let h = if max == r {
                ((g - b) / d).rem_euclid(6.0)
            } else if max == g {
                (b - r) / d + 2.0
            } else {
                (r - g) / d + 4.0
            };
            let bin = ((h / 6.0) * BINS as f32) as usize % BINS;
            let w = s * max;
            weight[bin] += w;
            sum[bin][0] += r * w;
            sum[bin][1] += g * w;
            sum[bin][2] += b * w;
        }
        i += step;
    }
    let best = (0..BINS).max_by(|&a, &b| weight[a].total_cmp(&weight[b])).unwrap_or(0);
    if weight[best] <= 0.0 {
        return (0x8a, 0xb4, 0xff);
    }
    let w = weight[best];
    let mut c = [sum[best][0] / w, sum[best][1] / w, sum[best][2] / w];
    // Lift towards white until it is bright enough on a dark background.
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
    fn red_wallpaper_gives_reddish_accent() {
        let (r, g, b) = accent_from_rgba(&solid(200, 20, 20), 64, 64);
        assert!(r > g && r > b, "{r} {g} {b}");
    }

    #[test]
    fn grey_wallpaper_falls_back() {
        assert_eq!(accent_from_rgba(&solid(90, 90, 90), 64, 64), (0x8a, 0xb4, 0xff));
    }

    #[test]
    fn dark_colours_are_lifted() {
        let (r, g, b) = accent_from_rgba(&solid(10, 20, 90), 64, 64);
        let lum = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
        assert!(lum > 120.0, "{lum}");
    }
}

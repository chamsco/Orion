//! Colours derived from one accent hue (normally the wallpaper's). Values
//! were matched against the reference bar on a pink wallpaper: island
//! hsl(h, .37, .15) to hsl(h, .37, .12), accent hsl(h, .59, .75).

pub type Rgba = (u8, u8, u8, u8);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub island_top: Rgba,
    pub island_bottom: Rgba,
    pub accent: Rgba,
    pub accent_soft: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    /// Open panels: tinted at the top (island_top), then these, near black.
    pub panel_mid: Rgba,
    pub panel_bottom: Rgba,
    /// Cards inside panels.
    pub card: Rgba,
    /// Switched-on tiles (Wi-Fi, Bluetooth) and the volume fill.
    pub tile_on: Rgba,
    pub tile_light: Rgba,
    /// Text on those light tiles.
    pub on_tile: Rgba,
}

pub fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } * 60.0;
    (h, s, l)
}

pub fn hsl(h: f32, s: f32, l: f32, a: u8) -> Rgba {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let f = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    (f(r), f(g), f(b), a)
}

impl Theme {
    /// Theme from the wallpaper's main colour: islands are a dark version of
    /// that colour, accents a light one.
    pub fn from_accent(r: u8, g: u8, b: u8) -> Self {
        Self::build(r, g, b, false, false)
    }

    /// `light`: pale frosted islands with dark text. `rich`: more of the
    /// wallpaper's colour in the islands and panels.
    pub fn build(r: u8, g: u8, b: u8, light: bool, rich: bool) -> Self {
        let (h, s, l) = rgb_to_hsl(r, g, b);
        // Grey (or near-white / near-black) wallpapers get a neutral bar
        // instead of a random tint.
        let chroma = s * (1.0 - (2.0 * l - 1.0).abs());
        let k = (s / 0.25).clamp(0.0, 1.0) * (chroma / 0.04).clamp(0.0, 1.0);
        // Vivid wallpapers get slightly more colourful islands.
        let si = (0.37 + 0.10 * ((s - 0.5) / 0.5).clamp(0.0, 1.0)) * if rich { 1.6 } else { 1.0 };
        // Neutral bars still need a visible accent: soft blue.
        let (ah, ak) = if k < 0.2 { (218.0, 1.0) } else { (h, k.max(0.4)) };
        if light {
            return Theme {
                island_top: hsl(h, si * k * 0.7, 0.95, 236),
                island_bottom: hsl(h, si * k * 0.7, 0.91, 236),
                accent: hsl(ah, 0.62 * ak, 0.46, 255),
                accent_soft: hsl(h, 0.40 * k, 0.84, 255),
                text: hsl(h, 0.30 * k, 0.11, 255),
                muted: hsl(h, 0.12 * k, 0.40, 255),
                panel_mid: hsl(h, 0.22 * k * if rich { 1.6 } else { 1.0 }, 0.95, 255),
                panel_bottom: hsl(h, 0.12 * k, 0.975, 255),
                card: hsl(h, 0.10 * k, 0.86, 200),
                tile_on: hsl(ah, 0.70 * ak, 0.50, 255),
                tile_light: hsl(ah, 0.55 * ak, 0.32, 255),
                on_tile: hsl(ah, 0.30 * ak, 0.97, 255),
            };
        }
        Theme {
            island_top: hsl(h, si * k, 0.15, 247),
            island_bottom: hsl(h, si * k, 0.12, 247),
            accent: hsl(ah, 0.59 * ak, 0.75, 255),
            accent_soft: hsl(h, 0.46 * k, 0.24, 255),
            text: hsl(h, 0.30 * k, 0.96, 255),
            muted: hsl(h, 0.14 * k, 0.68, 255),
            panel_mid: hsl(h, 0.30 * k * if rich { 1.6 } else { 1.0 }, if rich { 0.075 } else { 0.055 }, 255),
            panel_bottom: hsl(h, 0.20 * k, 0.025, 255),
            // see-through light sheet over the panel (Oriel: ~7% white)
            card: (255, 255, 255, 18),
            tile_on: hsl(ah, 0.70 * ak, 0.65, 255),
            tile_light: hsl(ah, 0.64 * ak, 0.91, 255),
            on_tile: hsl(ah, 0.70 * ak, 0.12, 255),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_reference_on_pink() {
        // Reference island top colour was (52, 24, 47) at hue ~311.
        let t = Theme::from_accent(229, 155, 216);
        let (r, g, b, _) = t.island_top;
        assert!((r as i32 - 52).abs() <= 4 && (g as i32 - 24).abs() <= 4 && (b as i32 - 47).abs() <= 4, "{r} {g} {b}");
    }

    #[test]
    fn hsl_round_trip() {
        let (h, s, l) = rgb_to_hsl(229, 155, 216);
        let (r, g, b, _) = hsl(h, s, l, 255);
        assert!((r as i32 - 229).abs() <= 1 && (g as i32 - 155).abs() <= 1 && (b as i32 - 216).abs() <= 1);
    }

    #[test]
    fn pale_pink_wallpaper_gives_dark_pink() {
        // Main colour of a near-white pastel pink wallpaper.
        let t = Theme::from_accent(245, 230, 239);
        let (r, g, b, _) = t.island_top;
        assert!(r > g + 15 && b > g + 10, "{r} {g} {b}");
    }

    #[test]
    fn blue_wallpaper_gives_dark_blue() {
        let t = Theme::from_accent(40, 90, 200);
        let (r, g, b, _) = t.island_top;
        assert!(b > r + 15 && b > g, "{r} {g} {b}");
    }

    #[test]
    fn grey_is_neutral() {
        let t = Theme::from_accent(120, 120, 120);
        let (r, g, b, _) = t.island_top;
        assert_eq!((r, g), (g, b));
    }
}

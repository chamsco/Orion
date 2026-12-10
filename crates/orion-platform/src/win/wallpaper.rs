use crate::palette;
use std::path::PathBuf;
use windows::Win32::Graphics::Gdi::{GetSysColor, COLOR_BACKGROUND};
use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

pub fn path() -> Option<PathBuf> {
    let mut buf = [0u16; 520];
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    (n > 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

/// Windows keeps a decoded copy of the current wallpaper here; it also
/// covers slideshows and Spotlight, whose source path is not reported.
fn transcoded() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("APPDATA")?).join("Microsoft\\Windows\\Themes\\TranscodedWallpaper");
    p.exists().then_some(p)
}

fn decode(p: &PathBuf) -> Option<image::DynamicImage> {
    image::ImageReader::open(p).ok()?.with_guessed_format().ok()?.decode().ok()
}

fn key_of(p: &PathBuf) -> String {
    format!("{}|{:?}", p.display(), std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

/// Main colour of the current wallpaper plus a cheap change key, so callers
/// only rebuild the theme when it changes. Solid-colour desktops use that
/// colour.
pub fn main_color() -> Option<((u8, u8, u8), String)> {
    let candidates: Vec<PathBuf> = path().into_iter().chain(transcoded()).collect();
    for p in &candidates {
        if let Some(img) = decode(p) {
            let small = img.thumbnail(128, 128).to_rgba8();
            let c = palette::main_color(small.as_raw(), small.width(), small.height());
            tracing::info!("wallpaper {} -> main colour {:?}", p.display(), c);
            return Some((c, key_of(p)));
        }
        tracing::debug!("cannot decode wallpaper {}", p.display());
    }
    if path().is_none() {
        let c = unsafe { GetSysColor(COLOR_BACKGROUND) };
        let rgb = ((c & 0xff) as u8, ((c >> 8) & 0xff) as u8, ((c >> 16) & 0xff) as u8);
        return Some((rgb, format!("solid|{c}")));
    }
    tracing::warn!("no readable wallpaper among {candidates:?}");
    None
}

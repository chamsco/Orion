use crate::palette;
use std::path::PathBuf;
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

/// Accent colour of the current wallpaper plus a cheap change key
/// (path + modified time) so callers only recompute when it changes.
pub fn accent() -> Option<((u8, u8, u8), String)> {
    let p = path()?;
    let key = format!("{}|{:?}", p.display(), std::fs::metadata(&p).and_then(|m| m.modified()).ok());
    let img = image::ImageReader::open(&p).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let small = img.thumbnail(96, 96).to_rgba8();
    Some((palette::accent_from_rgba(small.as_raw(), small.width(), small.height()), key))
}

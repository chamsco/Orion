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
///
/// `behind`: the average colour of the strip at the top middle of the
/// picture, where the islands sit, instead of the main colour.
pub fn main_color(behind: bool) -> Option<((u8, u8, u8), String)> {
    let candidates: Vec<PathBuf> = path().into_iter().chain(transcoded()).collect();
    for p in &candidates {
        if let Some(img) = decode(p) {
            let c = if behind {
                let (w, h) = (img.width(), img.height());
                let (sw, sh) = ((w * 6 / 10).max(1), (h * 6 / 100).max(1));
                let strip = img.crop_imm((w - sw) / 2, 0, sw, sh).thumbnail(96, 16).to_rgba8();
                palette::average(strip.as_raw())
            } else {
                let small = img.thumbnail(128, 128).to_rgba8();
                palette::main_color(small.as_raw(), small.width(), small.height())
            };
            tracing::info!("wallpaper {} -> colour {:?} (behind: {behind})", p.display(), c);
            return Some((c, format!("{}|{behind}", key_of(p))));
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

/// Put a picture on the desktop (every monitor), and remember it.
pub fn set(path: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETDESKWALLPAPER};
    let w = super::wide(path);
    unsafe {
        SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(w.as_ptr() as *mut _), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE).is_ok()
    }
}

fn is_picture(p: &std::path::Path) -> bool {
    matches!(
        p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
        Some("jpg" | "jpeg" | "png" | "bmp" | "webp")
    )
}

/// Wallpapers to offer: the ones Windows ships, then your own `extra` ones
/// (newest first). At most 23, so the picker stays one screen.
pub fn library(extra: &[String]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = extra.iter().rev().map(PathBuf::from).filter(|p| p.exists()).collect();
    let win = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Web\\Wallpaper");
    if let Ok(dirs) = std::fs::read_dir(&win) {
        let mut dirs: Vec<PathBuf> = dirs.flatten().map(|d| d.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for d in dirs {
            if let Ok(files) = std::fs::read_dir(&d) {
                let mut f: Vec<PathBuf> = files.flatten().map(|e| e.path()).filter(|p| is_picture(p)).collect();
                f.sort();
                out.extend(f);
            }
        }
    }
    out.dedup();
    out.truncate(23);
    out
}

/// A 16:9 thumbnail (cropped to fill), RGBA8.
pub fn thumbnail(p: &std::path::Path, w: u32, h: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::ImageReader::open(p).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let t = img.resize_to_fill(w, h, image::imageops::FilterType::Triangle).to_rgba8();
    Some((t.width(), t.height(), t.into_raw()))
}

/// Thumbnail of what is on the desktop now.
pub fn current_thumbnail(w: u32, h: u32) -> Option<(PathBuf, (u32, u32, Vec<u8>))> {
    for p in path().into_iter().chain(transcoded()) {
        if let Some(t) = thumbnail(&p, w, h) {
            return Some((p, t));
        }
    }
    None
}

/// Ask for a picture with the standard Open dialog. Blocks: call it on its
/// own thread.
pub fn pick_file() -> Option<String> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW};
    let filter: Vec<u16> = "Pictures\0*.jpg;*.jpeg;*.png;*.bmp;*.webp\0\0".encode_utf16().collect();
    let title = super::wide("Choose a wallpaper");
    let mut buf = vec![0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if !unsafe { GetOpenFileNameW(&mut ofn) }.as_bool() {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    (n > 0).then(|| String::from_utf16_lossy(&buf[..n]))
}

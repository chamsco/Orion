//! Data for Orion's Start: every installed app (the shell's Apps folder, the
//! same list Windows' "All apps" uses, desktop and Store apps alike), your
//! taskbar pins, recent files, and sharp shell icons for any of them.
use super::wide;
use std::path::{Path, PathBuf};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ};
use windows::Win32::UI::Shell::{
    IEnumShellItems, IShellItem, IShellItemImageFactory, IShellLinkW, SHCreateItemFromParsingName, SHGetKnownFolderItem,
    ShellLink, BHID_EnumItems, FOLDERID_AppsFolder, KF_FLAG_DEFAULT, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
    SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};

pub use super::apps::IconImage;

#[derive(Clone)]
pub struct LaunchItem {
    pub name: String,
    /// What to open: a path, a .lnk, or `shell:AppsFolder\<id>`.
    pub target: String,
    /// The executable behind it when known (to match running windows).
    pub exe: Option<String>,
    pub icon: Option<IconImage>,
    /// Recent files: the folder it is in.
    pub detail: String,
    /// Recent files: when it was last opened.
    pub when: Option<std::time::SystemTime>,
}

/// Call once on a worker thread before the functions below.
pub fn init_thread() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

fn pwstr_to_string(p: windows::core::PWSTR) -> String {
    let s = unsafe { p.to_string().unwrap_or_default() };
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

/// 32-bit HBITMAP to straight-alpha RGBA. Shell bitmaps are usually
/// premultiplied; if any colour exceeds its alpha they were not, and are kept.
fn hbitmap_rgba(hb: HBITMAP) -> Option<IconImage> {
    unsafe {
        let mut bm = BITMAP::default();
        GetObjectW(HGDIOBJ(hb.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(dc, hb, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        if lines == 0 {
            return None;
        }
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2); // BGRA -> RGBA
        }
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            for p in px.chunks_exact_mut(4) {
                p[3] = 255;
            }
        } else if !px.chunks_exact(4).any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]) {
            for p in px.chunks_exact_mut(4) {
                let a = p[3] as u32;
                if a > 0 && a < 255 {
                    for c in &mut p[..3] {
                        *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
        }
        Some(IconImage { width: w as u32, height: h as u32, rgba: px })
    }
}

fn item_icon(item: &IShellItem, size: i32) -> Option<IconImage> {
    unsafe {
        let f: IShellItemImageFactory = item.cast().ok()?;
        let hb = f.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let r = hbitmap_rgba(hb);
        let _ = DeleteObject(HGDIOBJ(hb.0));
        r
    }
}

/// Icon of a file, folder, shortcut or `shell:` name, at about `size` px.
pub fn shell_icon(path: &str, size: i32) -> Option<IconImage> {
    let w = wide(path);
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).ok()? };
    item_icon(&item, size)
}

/// Every app in the shell's Apps folder, sorted by name, with icons.
pub fn all_apps(icon_size: i32) -> Vec<LaunchItem> {
    let mut out = Vec::new();
    unsafe {
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else {
            return out;
        };
        let Ok(en) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return out };
        loop {
            let mut buf: [Option<IShellItem>; 1] = [None];
            let mut n = 0u32;
            if en.Next(&mut buf, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            let Some(item) = buf[0].take() else { break };
            let Ok(name) = item.GetDisplayName(SIGDN_NORMALDISPLAY).map(pwstr_to_string) else { continue };
            let Ok(id) = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).map(pwstr_to_string) else { continue };
            if name.is_empty() || id.is_empty() {
                continue;
            }
            let exe = id.to_lowercase().ends_with(".exe").then(|| id.clone());
            out.push(LaunchItem {
                name,
                target: format!("shell:AppsFolder\\{id}"),
                exe,
                icon: item_icon(&item, icon_size),
                detail: String::new(),
                when: None,
            });
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out.dedup_by(|a, b| a.name == b.name && a.target == b.target);
    out
}

/// Resolve a .lnk to its target path (empty for Store-app shortcuts).
pub fn lnk_target(lnk: &Path) -> Option<String> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        let w = wide(&lnk.display().to_string());
        pf.Load(PCWSTR(w.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        let s = String::from_utf16_lossy(&buf[..n]);
        (!s.is_empty()).then_some(s)
    }
}

fn lnk_name(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// Apps pinned to the Windows taskbar (its own shortcut folder), by name.
pub fn taskbar_pins(icon_size: i32) -> Vec<LaunchItem> {
    let Some(appdata) = std::env::var_os("APPDATA") else { return Vec::new() };
    let dir = PathBuf::from(appdata).join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar");
    let mut out: Vec<LaunchItem> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")))
        .map(|p| {
            let target = p.display().to_string();
            LaunchItem {
                name: lnk_name(&p),
                exe: lnk_target(&p),
                icon: shell_icon(&target, icon_size),
                target,
                detail: String::new(),
                when: None,
            }
        })
        .collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Most recently opened files and folders (Windows' Recent list).
pub fn recent(limit: usize, icon_size: i32) -> Vec<LaunchItem> {
    let Some(appdata) = std::env::var_os("APPDATA") else { return Vec::new() };
    let dir = PathBuf::from(appdata).join("Microsoft\\Windows\\Recent");
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let is_lnk = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"));
            let t = e.metadata().and_then(|m| m.modified()).ok()?;
            is_lnk.then_some((t, p))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files
        .into_iter()
        .take(limit)
        .map(|(t, p)| {
            let target = p.display().to_string();
            let real = lnk_target(&p);
            // Folder the file lives in ("Downloads"), when the link resolves.
            let detail = real
                .as_deref()
                .map(Path::new)
                .and_then(|r| r.parent())
                .and_then(|d| d.file_name())
                .map(|d| d.to_string_lossy().to_string())
                .unwrap_or_default();
            LaunchItem { name: lnk_name(&p), exe: None, icon: shell_icon(&target, icon_size), target, detail, when: Some(t) }
        })
        .collect()
}

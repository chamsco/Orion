//! The stash: what you copied (text and pictures), new screenshots, new
//! downloads, and notifications you chose to keep, collected so they stay at
//! hand. A clipboard listener and a folder watcher feed it; clipboard
//! content that password managers mark as private is never read in.
//! Pictures are saved as PNG under Orion's data folder; the list is kept in
//! `stash.json` so it survives restarts.
use super::wide;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, FOLDERID_Downloads, FOLDERID_Screenshots, SHGetKnownFolderPath, HDROP, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::*;

const KEEP: usize = 30;
const THUMB: u32 = 168;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Text,
    Image,
    File,
    /// A notification you kept.
    Note,
    /// A one-time code found in a notification.
    Code,
}

#[derive(Debug, Clone)]
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub kind: Kind,
    /// Text, file name, or the note's title.
    pub title: String,
    /// Where it came from: "Copied", "Screenshot", the folder, the app.
    pub sub: String,
    /// Full text for text and notes.
    #[serde(default)]
    pub text: String,
    pub path: Option<PathBuf>,
    /// Seconds since the Unix epoch.
    pub time: u64,
    #[serde(skip)]
    pub thumb: Option<Arc<Thumb>>,
}

#[derive(Default)]
pub struct State {
    pub rev: u64,
    /// Newest first.
    pub items: Vec<Entry>,
}

pub enum Command {
    Remove(u64),
    Clear,
    /// Put an item back on the clipboard (text, picture) or open it (file).
    Use(u64),
    Keep { title: String, body: String, app: String },
    /// A one-time code from a notification (`app` sent it).
    Code { code: String, app: String },
    /// Put some text on the clipboard.
    Copy(String),
}

pub struct StashHandle {
    pub state: Arc<Mutex<State>>,
    tx: Sender<Command>,
}

impl StashHandle {
    pub fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

struct Shared {
    state: Arc<Mutex<State>>,
    dir: PathBuf,
    next_id: Mutex<u64>,
    /// Clipboard sequence number of our own writes, so they are not stashed again.
    own_seq: Mutex<u32>,
    /// When the last picture came from the clipboard (screenshot dedup).
    last_clip_image: Mutex<Option<std::time::Instant>>,
}

impl Shared {
    fn new_id(&self) -> u64 {
        let mut n = self.next_id.lock().unwrap();
        *n += 1;
        *n
    }

    fn push(&self, mut e: Entry) {
        let mut st = self.state.lock().unwrap();
        // Same text or same file again: move it to the front instead.
        if let Some(pos) = st.items.iter().position(|x| {
            x.kind == e.kind && (((e.kind == Kind::Text || e.kind == Kind::Code) && x.text == e.text) || (e.kind == Kind::File && x.path == e.path))
        }) {
            let old = st.items.remove(pos);
            e.id = old.id;
        }
        st.items.insert(0, e);
        while st.items.len() > KEEP {
            if let Some(gone) = st.items.pop() {
                self.forget_file(&gone);
            }
        }
        st.rev += 1;
        self.save(&st);
    }

    /// Delete pictures that only exist because the stash saved them.
    fn forget_file(&self, e: &Entry) {
        if e.kind == Kind::Image {
            if let Some(p) = &e.path {
                if p.starts_with(&self.dir) {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }

    fn save(&self, st: &State) {
        let _ = std::fs::create_dir_all(&self.dir);
        if let Ok(json) = serde_json::to_vec_pretty(&st.items) {
            let tmp = self.dir.join("stash.json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, self.dir.join("stash.json"));
            }
        }
    }
}

pub fn spawn(dir: PathBuf) -> StashHandle {
    let state = Arc::new(Mutex::new(State::default()));
    let shared = Arc::new(Shared {
        state: state.clone(),
        dir,
        next_id: Mutex::new(0),
        own_seq: Mutex::new(0),
        last_clip_image: Mutex::new(None),
    });
    // Load what was kept last time.
    if let Ok(bytes) = std::fs::read(shared.dir.join("stash.json")) {
        if let Ok(mut items) = serde_json::from_slice::<Vec<Entry>>(&bytes) {
            items.retain(|e| e.path.as_ref().is_none_or(|p| p.exists()));
            for e in &mut items {
                if e.kind == Kind::Image {
                    e.thumb = e.path.as_deref().and_then(thumb_of_file);
                }
            }
            *shared.next_id.lock().unwrap() = items.iter().map(|e| e.id).max().unwrap_or(0);
            let mut st = state.lock().unwrap();
            st.items = items;
            st.rev += 1;
        }
    }
    let (tx, rx) = channel();
    let s = shared.clone();
    let _ = std::thread::Builder::new().name("orion-clipboard".into()).spawn(move || clipboard_thread(s));
    let s = shared.clone();
    let _ = std::thread::Builder::new().name("orion-stash".into()).spawn(move || worker(s, rx));
    StashHandle { state, tx }
}

// ---------------------------------------------------------------- pictures

fn thumb_of(img: &image::RgbaImage) -> Arc<Thumb> {
    let t = image::imageops::thumbnail(img, THUMB, THUMB * img.height() / img.width().max(1));
    Arc::new(Thumb { width: t.width(), height: t.height(), rgba: t.into_raw() })
}

fn thumb_of_file(p: &Path) -> Option<Arc<Thumb>> {
    let img = image::open(p).ok()?.to_rgba8();
    Some(thumb_of(&img))
}

fn is_picture(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"))
}

/// A device-independent bitmap (CF_DIB) to RGBA.
fn dib_to_rgba(b: &[u8]) -> Option<image::RgbaImage> {
    if b.len() < 40 {
        return None;
    }
    let u32_at = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let hsize = u32_at(0) as usize;
    let w = u32_at(4) as i32;
    let h = u32_at(8) as i32;
    let bpp = u16::from_le_bytes([b[14], b[15]]);
    let compression = u32_at(16);
    let clr_used = u32_at(32) as usize;
    if w <= 0 || h == 0 || !(bpp == 24 || bpp == 32) || w > 16384 || h.abs() > 16384 {
        return None;
    }
    let mut off = hsize;
    if compression == 3 && hsize == 40 {
        off += 12; // BI_BITFIELDS masks after a plain header
    }
    off += clr_used * 4;
    let (w, top_down, h) = (w as usize, h < 0, h.unsigned_abs() as usize);
    let stride = (w * bpp as usize / 8).div_ceil(4) * 4;
    if b.len() < off + stride * h {
        return None;
    }
    let mut img = image::RgbaImage::new(w as u32, h as u32);
    let mut any_alpha = false;
    for y in 0..h {
        let row = if top_down { y } else { h - 1 - y };
        let src = &b[off + row * stride..];
        for x in 0..w {
            let px = if bpp == 32 {
                let p = &src[x * 4..x * 4 + 4];
                if p[3] != 0 {
                    any_alpha = true;
                }
                [p[2], p[1], p[0], p[3]]
            } else {
                let p = &src[x * 3..x * 3 + 3];
                [p[2], p[1], p[0], 255]
            };
            img.put_pixel(x as u32, y as u32, image::Rgba(px));
        }
    }
    if bpp == 32 && !any_alpha {
        for p in img.pixels_mut() {
            p.0[3] = 255;
        }
    }
    Some(img)
}

fn rgba_to_dib(img: &image::RgbaImage) -> Vec<u8> {
    let (w, h) = (img.width(), img.height());
    let mut out = Vec::with_capacity(40 + (w * h * 4) as usize);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes()); // bottom-up
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(w * h * 4).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    for y in (0..h).rev() {
        for x in 0..w {
            let p = img.get_pixel(x, y).0;
            out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    out
}

// ---------------------------------------------------------------- clipboard

unsafe fn global_bytes(h: HANDLE) -> Option<Vec<u8>> {
    let g = HGLOBAL(h.0);
    let p = unsafe { GlobalLock(g) } as *const u8;
    if p.is_null() {
        return None;
    }
    let n = unsafe { GlobalSize(g) };
    let v = unsafe { std::slice::from_raw_parts(p, n) }.to_vec();
    let _ = unsafe { GlobalUnlock(g) };
    Some(v)
}

fn format_id(name: &str) -> u32 {
    let w = wide(name);
    unsafe { RegisterClipboardFormatW(PCWSTR(w.as_ptr())) }
}

enum Clip {
    Text(String),
    Image(image::RgbaImage),
    Files(Vec<PathBuf>),
}

/// Read what was just copied. Content marked private (password managers
/// set these formats) is skipped.
unsafe fn read_clipboard(owner: HWND) -> Option<Clip> {
    let mut opened = false;
    for _ in 0..6 {
        if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
            opened = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    if !opened {
        return None;
    }
    let result = (|| unsafe {
        let has = |f: u32| IsClipboardFormatAvailable(f).is_ok();
        if has(format_id("ExcludeClipboardContentFromMonitorProcessing")) || has(format_id("Clipboard Viewer Ignore")) {
            return None;
        }
        let history = format_id("CanIncludeInClipboardHistory");
        if has(history) {
            if let Some(b) = GetClipboardData(history).ok().and_then(|h| global_bytes(h)) {
                if b.len() >= 4 && u32::from_le_bytes([b[0], b[1], b[2], b[3]]) == 0 {
                    return None;
                }
            }
        }
        if has(CF_HDROP.0 as u32) {
            let h = GetClipboardData(CF_HDROP.0 as u32).ok()?;
            let drop = HDROP(h.0);
            let n = DragQueryFileW(drop, u32::MAX, None);
            let mut files = Vec::new();
            for i in 0..n.min(20) {
                let mut buf = [0u16; 1024];
                let len = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                files.push(PathBuf::from(String::from_utf16_lossy(&buf[..len])));
            }
            return (!files.is_empty()).then_some(Clip::Files(files));
        }
        if has(CF_UNICODETEXT.0 as u32) {
            let b = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|h| global_bytes(h))?;
            let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
            let s = String::from_utf16_lossy(&units);
            return (!s.trim().is_empty()).then_some(Clip::Text(s));
        }
        let png = format_id("PNG");
        if has(png) {
            if let Some(b) = GetClipboardData(png).ok().and_then(|h| global_bytes(h)) {
                if let Ok(img) = image::load_from_memory(&b) {
                    return Some(Clip::Image(img.to_rgba8()));
                }
            }
        }
        if has(CF_DIB.0 as u32) {
            let b = GetClipboardData(CF_DIB.0 as u32).ok().and_then(|h| global_bytes(h))?;
            return dib_to_rgba(&b).map(Clip::Image);
        }
        None
    })();
    let _ = unsafe { CloseClipboard() };
    result
}

unsafe fn set_global(format: u32, bytes: &[u8]) -> bool {
    let Ok(g) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }) else { return false };
    let p = unsafe { GlobalLock(g) } as *mut u8;
    if p.is_null() {
        return false;
    }
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()) };
    let _ = unsafe { GlobalUnlock(g) };
    unsafe { SetClipboardData(format, Some(HANDLE(g.0))) }.is_ok()
}

fn write_clipboard(shared: &Shared, text: Option<&str>, picture: Option<&Path>) {
    unsafe {
        let mut opened = false;
        for _ in 0..6 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        if !opened {
            return;
        }
        let _ = EmptyClipboard();
        if let Some(t) = text {
            let mut w: Vec<u8> = t.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            w.extend_from_slice(&[0, 0]);
            set_global(CF_UNICODETEXT.0 as u32, &w);
        }
        if let Some(p) = picture {
            if let Ok(img) = image::open(p) {
                let img = img.to_rgba8();
                set_global(CF_DIB.0 as u32, &rgba_to_dib(&img));
                if let Ok(png) = std::fs::read(p).map(|b| if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) { b } else { Vec::new() }) {
                    if !png.is_empty() {
                        set_global(format_id("PNG"), &png);
                    }
                }
            }
        }
        let _ = CloseClipboard();
        *shared.own_seq.lock().unwrap() = GetClipboardSequenceNumber();
    }
}

static CLIP_SHARED: Mutex<Option<Arc<Shared>>> = Mutex::new(None);

unsafe extern "system" fn clip_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        let shared = CLIP_SHARED.lock().unwrap().clone();
        if let Some(s) = shared {
            let seq = unsafe { GetClipboardSequenceNumber() };
            if seq != *s.own_seq.lock().unwrap() {
                if let Some(c) = unsafe { read_clipboard(h) } {
                    take_clip(&s, c);
                }
            }
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(h, msg, w, l) }
}

fn take_clip(s: &Shared, c: Clip) {
    let time = now_secs();
    match c {
        Clip::Text(t) => {
            let one_line: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
            let title: String = one_line.chars().take(120).collect();
            let text: String = t.chars().take(20_000).collect();
            s.push(Entry { id: s.new_id(), kind: Kind::Text, title, sub: "Copied".into(), text, path: None, time, thumb: None });
        }
        Clip::Image(img) => {
            let _ = std::fs::create_dir_all(&s.dir);
            let id = s.new_id();
            let path = s.dir.join(format!("clip-{time}-{id}.png"));
            if img.save(&path).is_err() {
                return;
            }
            *s.last_clip_image.lock().unwrap() = Some(std::time::Instant::now());
            let title = format!("{} × {}", img.width(), img.height());
            s.push(Entry { id, kind: Kind::Image, title, sub: "Picture".into(), text: String::new(), path: Some(path), time, thumb: Some(thumb_of(&img)) });
        }
        Clip::Files(files) => {
            for f in files.into_iter().rev() {
                add_file(s, &f, "Copied");
            }
        }
    }
}

fn add_file(s: &Shared, f: &Path, from: &str) {
    let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let thumb = if is_picture(f) { thumb_of_file(f) } else { None };
    let kind = if thumb.is_some() { Kind::Image } else { Kind::File };
    s.push(Entry { id: s.new_id(), kind, title: name, sub: from.into(), text: String::new(), path: Some(f.to_path_buf()), time: now_secs(), thumb });
}

fn clipboard_thread(s: Arc<Shared>) {
    *CLIP_SHARED.lock().unwrap() = Some(s);
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let class = wide("OrionClipboard");
        let wc = WNDCLASSW { lpfnWndProc: Some(clip_proc), hInstance: inst.into(), lpszClassName: PCWSTR(class.as_ptr()), ..Default::default() };
        RegisterClassW(&wc);
        let Ok(h) = CreateWindowExW(
            Default::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR(class.as_ptr()),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(inst.into()),
            None,
        ) else {
            tracing::warn!("stash: no clipboard window");
            return;
        };
        if let Err(e) = AddClipboardFormatListener(h) {
            tracing::warn!("stash: clipboard listener failed: {e}");
            return;
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

// ---------------------------------------------------------------- folders + commands

/// Files that are still being written by a browser or a copy.
fn is_partial(p: &Path) -> bool {
    let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    n.starts_with('~') || n.starts_with('.') || [".crdownload", ".part", ".partial", ".tmp", ".download", ".opdownload"].iter().any(|e| n.ends_with(e))
}

struct Watch {
    dir: PathBuf,
    label: &'static str,
    since: SystemTime,
    /// Seen with this size on the previous pass (wait until it stops growing).
    pending: std::collections::HashMap<PathBuf, u64>,
    done: std::collections::HashSet<PathBuf>,
}

impl Watch {
    fn new(dir: PathBuf, label: &'static str) -> Self {
        Self { dir, label, since: SystemTime::now(), pending: Default::default(), done: Default::default() }
    }

    /// New, complete files since the last pass.
    fn poll(&mut self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return out };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(md) = e.metadata() else { continue };
            if !md.is_file() || is_partial(&p) || self.done.contains(&p) {
                continue;
            }
            let fresh = md.created().or_else(|_| md.modified()).is_ok_and(|t| t > self.since);
            if !fresh {
                continue;
            }
            let size = md.len();
            match self.pending.get(&p) {
                Some(&s) if s == size && size > 0 => {
                    self.pending.remove(&p);
                    self.done.insert(p.clone());
                    out.push(p);
                }
                _ => {
                    self.pending.insert(p, size);
                }
            }
        }
        out
    }
}

fn worker(s: Arc<Shared>, rx: Receiver<Command>) {
    let mut watches: Vec<Watch> = Vec::new();
    if let Some(d) = known_folder(&FOLDERID_Screenshots) {
        watches.push(Watch::new(d, "Screenshot"));
    }
    if let Some(d) = known_folder(&FOLDERID_Downloads) {
        watches.push(Watch::new(d, "Downloads"));
    }
    loop {
        match rx.recv_timeout(Duration::from_millis(1500)) {
            Ok(c) => command(&s, c),
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        for w in &mut watches {
            for f in w.poll() {
                // A screenshot already arrived through the clipboard a moment ago.
                if w.label == "Screenshot" {
                    let recent = s.last_clip_image.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_secs(8));
                    if recent {
                        continue;
                    }
                }
                add_file(&s, &f, w.label);
            }
        }
    }
}

fn command(s: &Shared, c: Command) {
    match c {
        Command::Remove(id) => {
            let mut st = s.state.lock().unwrap();
            if let Some(pos) = st.items.iter().position(|e| e.id == id) {
                let gone = st.items.remove(pos);
                s.forget_file(&gone);
                st.rev += 1;
                s.save(&st);
            }
        }
        Command::Clear => {
            let mut st = s.state.lock().unwrap();
            for e in std::mem::take(&mut st.items) {
                s.forget_file(&e);
            }
            st.rev += 1;
            s.save(&st);
        }
        Command::Copy(t) => write_clipboard(s, Some(&t), None),
        Command::Use(id) => {
            let e = s.state.lock().unwrap().items.iter().find(|e| e.id == id).cloned();
            let Some(e) = e else { return };
            match e.kind {
                Kind::Text | Kind::Note | Kind::Code => write_clipboard(s, Some(&e.text), None),
                Kind::Image => write_clipboard(s, None, e.path.as_deref()),
                Kind::File => {
                    if let Some(p) = &e.path {
                        super::user::open(&p.display().to_string(), None);
                    }
                }
            }
        }
        Command::Code { code, app } => {
            s.push(Entry { id: s.new_id(), kind: Kind::Code, title: code.clone(), sub: app, text: code, path: None, time: now_secs(), thumb: None });
        }
        Command::Keep { title, body, app } => {
            let text = if body.is_empty() { title.clone() } else { format!("{title}\n{body}") };
            s.push(Entry { id: s.new_id(), kind: Kind::Note, title, sub: app, text, path: None, time: now_secs(), thumb: None });
        }
    }
}

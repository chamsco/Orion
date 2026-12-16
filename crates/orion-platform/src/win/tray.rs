//! Orion's own tray host: the icons apps put in the notification area
//! ("Background" in the home panel).
//!
//! Apps add their icons with Shell_NotifyIcon, which sends WM_COPYDATA to the
//! first top-level window of class `Shell_TrayWnd`. Orion registers a hidden
//! window of that class above Explorer's, reads every message, and passes
//! each one on to Explorer unchanged, so Explorer's tray stays complete and
//! takes over the moment Orion's window is gone (close or crash). After
//! starting and after stopping, Orion broadcasts "TaskbarCreated", which
//! makes every app add its icons again.
//!
//! Clicks are window messages posted to the app's own window, exactly what
//! Explorer does. No hooks, no injected input.
use super::apps::{hicon_rgba, IconImage};
use super::wide;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;
const NIF_STATE: u32 = 0x8;
const NIF_GUID: u32 = 0x20;
const NIS_HIDDEN: u32 = 0x1;
const NIN_SELECT: u32 = WM_USER;
const SIGNATURE: u32 = 0x3475_3423;

/// NOTIFYICONDATAW as the shell sends it between processes: handles are 32
/// bits wide whatever the sender's bitness.
#[repr(C)]
#[derive(Clone, Copy)]
struct Nid32 {
    cb_size: u32,
    hwnd: u32,
    uid: u32,
    flags: u32,
    callback: u32,
    hicon: u32,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: [u8; 16],
    balloon_icon: u32,
}

#[derive(Debug, Clone)]
pub struct TrayIcon {
    /// The app's window that gets the clicks.
    pub owner: isize,
    pub uid: u32,
    pub guid: Option<[u8; 16]>,
    pub callback: u32,
    pub version: u32,
    pub tip: String,
    pub icon: Option<IconImage>,
    pub hidden: bool,
    /// Bumped when the picture changes, so the UI only rebuilds then.
    pub icon_rev: u64,
}

impl TrayIcon {
    fn is(&self, owner: isize, uid: u32, guid: Option<[u8; 16]>) -> bool {
        match (guid, self.guid) {
            (Some(a), Some(b)) => a == b,
            _ => self.owner == owner && self.uid == uid,
        }
    }
}

#[derive(Default)]
struct State {
    icons: Vec<TrayIcon>,
    rev: u64,
    next_icon_rev: u64,
}

static STATE: Mutex<State> = Mutex::new(State { icons: Vec::new(), rev: 0, next_icon_rev: 1 });
static OURS: AtomicIsize = AtomicIsize::new(0);

fn text(w: &[u16]) -> String {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n]).trim().to_string()
}

fn handle(msg: u32, n: &Nid32, have: usize) {
    let owner = n.hwnd as i32 as isize;
    let has_guid = n.flags & NIF_GUID != 0 && have >= std::mem::offset_of!(Nid32, guid) + 16;
    let guid = has_guid.then_some(n.guid);
    let mut st = STATE.lock().unwrap();
    let pos = st.icons.iter().position(|i| i.is(owner, n.uid, guid));
    match msg {
        NIM_DELETE => {
            if let Some(p) = pos {
                st.icons.remove(p);
                st.rev += 1;
            }
            return;
        }
        NIM_SETVERSION => {
            if let Some(p) = pos {
                st.icons[p].version = n.version;
            }
            return;
        }
        NIM_ADD | NIM_MODIFY => {}
        _ => return,
    }
    let p = match pos {
        Some(p) => p,
        None => {
            // a MODIFY for an icon we never saw counts as an ADD (apps that
            // were running before Orion's tray existed)
            if msg == NIM_MODIFY && n.flags & NIF_ICON == 0 {
                return;
            }
            st.icons.push(TrayIcon {
                owner,
                uid: n.uid,
                guid,
                callback: 0,
                version: 0,
                tip: String::new(),
                icon: None,
                hidden: false,
                icon_rev: 0,
            });
            st.icons.len() - 1
        }
    };
    let next = st.next_icon_rev;
    let i = &mut st.icons[p];
    if owner != 0 {
        i.owner = owner;
    }
    if n.flags & NIF_MESSAGE != 0 {
        i.callback = n.callback;
    }
    if n.flags & NIF_TIP != 0 {
        i.tip = text(&n.tip);
    }
    if n.flags & NIF_STATE != 0 && have >= std::mem::offset_of!(Nid32, state_mask) + 4 && n.state_mask & NIS_HIDDEN != 0 {
        i.hidden = n.state & NIS_HIDDEN != 0;
    }
    let mut bump = false;
    if n.flags & NIF_ICON != 0 {
        let h = HICON(n.hicon as i32 as isize as *mut _);
        i.icon = if h.is_invalid() { None } else { hicon_rgba(h) };
        i.icon_rev = next;
        bump = true;
    }
    if bump {
        st.next_icon_rev += 1;
    }
    st.rev += 1;
}

/// Explorer's own tray window (the one that is not ours).
fn explorer_tray() -> Option<HWND> {
    let class = wide("Shell_TrayWnd");
    let ours = OURS.load(Ordering::SeqCst);
    let mut prev: Option<HWND> = None;
    unsafe {
        while let Ok(h) = FindWindowExW(None, prev, PCWSTR(class.as_ptr()), PCWSTR::null()) {
            if h.0 as isize != ours {
                return Some(h);
            }
            prev = Some(h);
        }
    }
    None
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA && l.0 != 0 {
        let cds = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
        let mut handled = false;
        if cds.dwData == 1 && cds.cbData as usize >= 8 + 24 && !cds.lpData.is_null() {
            let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
            let sig = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
            let m = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
            if sig == SIGNATURE {
                // copy what was sent into a zeroed struct (older apps send less)
                let mut n: Nid32 = unsafe { std::mem::zeroed() };
                let have = (bytes.len() - 8).min(std::mem::size_of::<Nid32>());
                unsafe {
                    std::ptr::copy_nonoverlapping(bytes[8..].as_ptr(), &mut n as *mut Nid32 as *mut u8, have);
                }
                // never let a bad message take Orion down
                let _ = std::panic::catch_unwind(|| handle(m, &n, have));
                handled = true;
            }
        }
        // Explorer always gets the message too.
        let mut result = 0usize;
        if let Some(ex) = explorer_tray() {
            unsafe {
                SendMessageTimeoutW(ex, WM_COPYDATA, w, l, SMTO_ABORTIFHUNG, 2000, Some(&mut result));
            }
        }
        return LRESULT(if handled { 1 } else { result as isize });
    }
    unsafe { DefWindowProcW(h, msg, w, l) }
}

/// Tell every app to add its tray icons again.
pub fn announce() {
    unsafe {
        let m = RegisterWindowMessageW(PCWSTR(wide("TaskbarCreated").as_ptr()));
        if m != 0 {
            let _ = PostMessageW(Some(HWND_BROADCAST), m, WPARAM(0), LPARAM(0));
        }
    }
}

/// Start the tray host. Must run on the UI thread (it pumps the messages).
pub fn start() -> bool {
    if OURS.load(Ordering::SeqCst) != 0 {
        return true;
    }
    let class = wide("Shell_TrayWnd");
    unsafe {
        let Ok(hi) = GetModuleHandleW(PCWSTR::null()) else { return false };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hi.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc); // fails harmlessly if already registered
        let Ok(h) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hi.into()),
            None,
        ) else {
            return false;
        };
        OURS.store(h.0 as isize, Ordering::SeqCst);
        keep_first();
        // apps running at a lower integrity level (sandboxed ones) must be
        // able to reach the tray, as they reach Explorer's
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
    }
    announce();
    tracing::info!("tray host started");
    true
}

/// Stop: Explorer's tray gets everything again.
pub fn stop() {
    let h = OURS.swap(0, Ordering::SeqCst);
    if h == 0 {
        return;
    }
    unsafe {
        let _ = DestroyWindow(HWND(h as *mut _));
    }
    {
        let mut st = STATE.lock().unwrap();
        st.icons.clear();
        st.rev += 1;
    }
    announce();
    tracing::info!("tray host stopped");
}

pub fn running() -> bool {
    OURS.load(Ordering::SeqCst) != 0
}

/// Stay the first `Shell_TrayWnd` in z-order (Explorer re-raises its own),
/// and forget icons whose window has gone (the app crashed). Call every second.
pub fn keep_first() {
    let h = OURS.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    unsafe {
        let _ = SetWindowPos(
            HWND(h as *mut _),
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING,
        );
    }
    let mut st = STATE.lock().unwrap();
    let before = st.icons.len();
    st.icons.retain(|i| unsafe { IsWindow(Some(HWND(i.owner as *mut _))).as_bool() });
    if st.icons.len() != before {
        st.rev += 1;
    }
}

/// (rev, visible icons). Rebuild the UI only when `rev` changed.
pub fn snapshot() -> (u64, Vec<TrayIcon>) {
    let st = STATE.lock().unwrap();
    (st.rev, st.icons.iter().filter(|i| !i.hidden).cloned().collect())
}

pub fn rev() -> u64 {
    STATE.lock().unwrap().rev
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Click {
    Left,
    Right,
    Double,
}

/// Click an icon as Explorer would: the app gets its callback message.
/// `x`, `y`: where on screen (the app puts its menu there).
/// Shift + right-click: end the program that owns this tray icon. Never
/// Orion itself or Windows' own shell programs. True if it was ended.
pub fn quit(icon: &TrayIcon) -> bool {
    use windows::Win32::Foundation::{CloseHandle, HWND};
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(HWND(icon.owner as *mut core::ffi::c_void), Some(&mut pid));
    }
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    let exe = super::game::exe_path_of_pid(pid).unwrap_or_default().to_lowercase();
    let name = exe.rsplit(['\\', '/']).next().unwrap_or("");
    if name.is_empty() || ["explorer.exe", "orion.exe", "orion-guard.exe", "orion-helper.exe", "svchost.exe", "csrss.exe", "winlogon.exe", "dwm.exe", "sihost.exe", "shellexperiencehost.exe", "searchhost.exe", "startmenuexperiencehost.exe"].contains(&name) {
        tracing::info!("not ending {name}: a Windows or Orion program");
        return false;
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) else { return false };
        let ok = TerminateProcess(h, 1).is_ok();
        let _ = CloseHandle(h);
        tracing::info!("ended {name} from its tray icon: {ok}");
        ok
    }
}

pub fn click(icon: &TrayIcon, kind: Click, x: i32, y: i32) {
    let owner = HWND(icon.owner as *mut _);
    unsafe {
        // let the app bring its window or menu to the front
        let mut pid = 0u32;
        GetWindowThreadProcessId(owner, Some(&mut pid));
        if pid != 0 {
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
        }
    }
    let v4 = icon.version >= 4;
    let wparam = if v4 { ((x as u32 & 0xffff) | ((y as u32 & 0xffff) << 16)) as usize } else { icon.uid as usize };
    let lp = |m: u32| -> isize { if v4 { (m | (icon.uid << 16)) as isize } else { m as isize } };
    let msgs: &[u32] = match (kind, v4) {
        (Click::Left, true) => &[WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT],
        (Click::Left, false) => &[WM_LBUTTONDOWN, WM_LBUTTONUP],
        (Click::Double, _) => &[WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP],
        (Click::Right, true) => &[WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU],
        (Click::Right, false) => &[WM_RBUTTONDOWN, WM_RBUTTONUP],
    };
    for &m in msgs {
        unsafe {
            let _ = PostMessageW(Some(owner), icon.callback, WPARAM(wparam), LPARAM(lp(m)));
        }
    }
}

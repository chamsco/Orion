//! The Windows key opens Orion's Start. A low-level keyboard hook sees the
//! key; when it is pressed and released on its own, the release is held
//! back, a "mask" key (0xE8, unassigned) is slipped in so the shell does not
//! open its own Start menu, the release is sent on, and Orion is told.
//! Every combination (Win+E, Win+Shift+S, ...) passes untouched.
//!
//! The hook is only installed while it is needed and is removed in game
//! mode: anti-cheat software watches for keyboard hooks.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_LWIN, VK_RWIN,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Set when the Windows key was tapped on its own; taken by the UI thread.
pub static TAPPED: AtomicBool = AtomicBool::new(false);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static OTHER: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
const WM_RELEASE_WIN: u32 = WM_APP + 7;
const MASK_KEY: u16 = 0xE8;

pub fn take_tap() -> bool {
    TAPPED.swap(false, Ordering::SeqCst)
}

pub fn installed() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

unsafe extern "system" fn hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        let injected = k.flags.0 & LLKHF_INJECTED.0 != 0;
        let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let is_win = k.vkCode == VK_LWIN.0 as u32 || k.vkCode == VK_RWIN.0 as u32;
        if !injected {
            if is_win && down {
                if !WIN_DOWN.swap(true, Ordering::SeqCst) {
                    OTHER.store(false, Ordering::SeqCst);
                }
            } else if is_win {
                WIN_DOWN.store(false, Ordering::SeqCst);
                if !OTHER.load(Ordering::SeqCst) {
                    // Tapped alone: hold this release back; the hook thread
                    // sends mask + release once this call has returned.
                    let t = THREAD.load(Ordering::SeqCst);
                    unsafe {
                        let _ = PostThreadMessageW(t, WM_RELEASE_WIN, WPARAM(k.vkCode as usize), LPARAM(0));
                    }
                    TAPPED.store(true, Ordering::SeqCst);
                    return LRESULT(1);
                }
            } else if down && WIN_DOWN.load(Ordering::SeqCst) {
                OTHER.store(true, Ordering::SeqCst);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

fn key(vk: u16, up: bool, extended: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

/// Install the hook on its own thread (no-op if already installed).
pub fn install() {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("orion-winkey".into()).spawn(|| unsafe {
        let me = GetCurrentThreadId();
        // Make sure the thread has a message queue before anyone posts to it.
        let mut m = MSG::default();
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let Ok(h) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(inst.into()), 0) else {
            tracing::warn!("winkey: hook refused");
            RUNNING.store(false, Ordering::SeqCst);
            return;
        };
        THREAD.store(me, Ordering::SeqCst);
        tracing::info!("winkey: hook installed");
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.message == WM_RELEASE_WIN {
                let vk = m.wParam.0 as u16;
                let seq = [key(MASK_KEY, false, false), key(MASK_KEY, true, false), key(vk, true, true)];
                SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
                continue;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        let _ = UnhookWindowsHookEx(h);
        WIN_DOWN.store(false, Ordering::SeqCst);
        THREAD.store(0, Ordering::SeqCst);
        RUNNING.store(false, Ordering::SeqCst);
        tracing::info!("winkey: hook removed");
    });
}

/// Remove the hook (game mode, or Orion's Start switched off).
pub fn uninstall() {
    let t = THREAD.load(Ordering::SeqCst);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

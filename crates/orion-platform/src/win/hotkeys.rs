//! Global keys for the teleprompter, so it can be driven while another app
//! (a recorder, a browser) has the keyboard: Ctrl+Alt+P opens/closes it,
//! Ctrl+Alt+Down / Up go to the next / previous sentence. Plain
//! RegisterHotKey (no hook). Off in game mode.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, SetTimer, TranslateMessage, MSG, WM_HOTKEY, WM_TIMER};

static WANT: AtomicBool = AtomicBool::new(false);
static START: Once = Once::new();
pub static NEXT: AtomicBool = AtomicBool::new(false);
pub static PREV: AtomicBool = AtomicBool::new(false);
pub static TOGGLE: AtomicBool = AtomicBool::new(false);

/// (id, virtual key): P, Down, Up
const KEYS: [(i32, u32); 3] = [(0x0B01, 0x50), (0x0B02, 0x28), (0x0B03, 0x26)];

pub fn set_enabled(on: bool) {
    WANT.store(on, Ordering::SeqCst);
    if on {
        START.call_once(|| {
            let _ = std::thread::Builder::new().name("orion-hotkeys".into()).spawn(run);
        });
    }
}

/// Take a flag the UI thread reads.
pub fn take(flag: &AtomicBool) -> bool {
    flag.swap(false, Ordering::SeqCst)
}

fn run() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        SetTimer(None, 1, 700, None);
        let mut registered = false;
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            match msg.message {
                WM_HOTKEY => match msg.wParam.0 as i32 {
                    0x0B01 => TOGGLE.store(true, Ordering::SeqCst),
                    0x0B02 => NEXT.store(true, Ordering::SeqCst),
                    0x0B03 => PREV.store(true, Ordering::SeqCst),
                    _ => {}
                },
                WM_TIMER => {
                    let want = WANT.load(Ordering::SeqCst);
                    if want && !registered {
                        registered = true;
                        for (id, vk) in KEYS {
                            if RegisterHotKey(None, id, HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0 | MOD_NOREPEAT.0), vk).is_err() {
                                tracing::warn!("Ctrl+Alt+{vk:#x} is taken by another program");
                            }
                        }
                    } else if !want && registered {
                        registered = false;
                        for (id, _) in KEYS {
                            let _ = UnregisterHotKey(None, id);
                        }
                    }
                }
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

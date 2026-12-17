//! Windows' own volume pop-up stays away: while this is on, Orion takes the
//! three volume keys (RegisterHotKey, no hook) and changes the volume itself,
//! so Windows never sees the key and never draws its pop-up. Orion's pill
//! shows the level instead (the volume watcher notices the change).
//! Off in game mode, and when another program already owns a key.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use windows::Win32::Media::Audio::eRender;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, SetTimer, TranslateMessage, MSG, WM_HOTKEY, WM_TIMER};

static WANT: AtomicBool = AtomicBool::new(false);
static START: Once = Once::new();

/// (hot key id, virtual key)
const KEYS: [(i32, u32); 3] = [(0x0A01, 0xAD), (0x0A02, 0xAE), (0x0A03, 0xAF)];
/// One press changes the volume by this much, as Windows does.
const STEP: f32 = 0.02;

/// Turn taking the volume keys on or off. Cheap to call every second.
pub fn set_enabled(on: bool) {
    WANT.store(on, Ordering::SeqCst);
    if on {
        START.call_once(|| {
            let _ = std::thread::Builder::new().name("orion-mediakeys".into()).spawn(run);
        });
    }
}

fn press(id: i32) {
    let Some(e) = super::qs::endpoint(eRender) else { return };
    unsafe {
        match id {
            0x0A01 => {
                let m = e.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let _ = e.SetMute(!m, std::ptr::null());
            }
            _ => {
                let v = e.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                let nv = if id == 0x0A03 { v + STEP } else { v - STEP }.clamp(0.0, 1.0);
                let _ = e.SetMasterVolumeLevelScalar(nv, std::ptr::null());
                if id == 0x0A03 {
                    let _ = e.SetMute(false, std::ptr::null());
                }
            }
        }
    }
}

fn run() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        // a timer on this thread keeps the keys in step with the setting
        SetTimer(None, 1, 700, None);
        let mut registered = false;
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            match msg.message {
                WM_HOTKEY => press(msg.wParam.0 as i32),
                WM_TIMER => {
                    let want = WANT.load(Ordering::SeqCst);
                    if want && !registered {
                        registered = true;
                        for (id, vk) in KEYS {
                            if RegisterHotKey(None, id, HOT_KEY_MODIFIERS(0), vk).is_err() {
                                tracing::warn!("volume key {vk:#x} is taken by another program; Windows' pop-up may still show");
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

//! Small system helpers: the user's first name, opening things, the mouse.
use super::{hwnd, wide, RawHwnd};
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Foundation::IPropertyValue;
use windows::System::{KnownUserProperties, User};
use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, PostMessageW, MB_ICONASTERISK, SW_SHOWNORMAL, WM_CLOSE};

fn first_word(s: &str) -> Option<String> {
    let w = s.split_whitespace().next()?.trim_matches(|c: char| !c.is_alphanumeric());
    (!w.is_empty()).then(|| w.to_string())
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// First name for the greeting: the Microsoft account's first name, else
/// the display name's first word, else the login name. May block briefly;
/// call off the UI thread.
pub fn first_name() -> String {
    unsafe {
        let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
    }
    let winrt = || -> windows::core::Result<String> {
        let users = User::FindAllAsync()?.join()?;
        let u = users.GetAt(0)?;
        let v = u.GetPropertyAsync(&KnownUserProperties::FirstName()?)?.join()?;
        Ok(v.cast::<IPropertyValue>()?.GetString()?.to_string_lossy())
    };
    if let Ok(n) = winrt() {
        if let Some(w) = first_word(&n) {
            return w;
        }
    }
    let mut buf = [0u16; 256];
    let mut n = buf.len() as u32;
    if unsafe { GetUserNameExW(NameDisplay, Some(PWSTR(buf.as_mut_ptr())), &mut n) } != 0 {
        if let Some(w) = first_word(&String::from_utf16_lossy(&buf[..n as usize])) {
            return w;
        }
    }
    std::env::var("USERNAME").ok().and_then(|u| first_word(&u.replace(['.', '_'], " "))).map(|w| capitalise(&w)).unwrap_or_default()
}

/// Open a file, folder, program or URI (e.g. "ms-settings:dateandtime")
/// the way Explorer would.
pub fn open(target: &str, args: Option<&str>) {
    let t = wide(target);
    let a = args.map(wide);
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(wide("open").as_ptr()),
            PCWSTR(t.as_ptr()),
            a.as_ref().map(|v| PCWSTR(v.as_ptr())).unwrap_or(PCWSTR::null()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Politely ask a window to close (same as its X button).
pub fn close_window(h: RawHwnd) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// Is a mouse button down right now (anywhere on screen)? Reading the
/// button state is passive: no hook, nothing injected.
pub fn mouse_down() -> bool {
    unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 }
}

pub fn chime() {
    unsafe {
        let _ = MessageBeep(MB_ICONASTERISK);
    }
}


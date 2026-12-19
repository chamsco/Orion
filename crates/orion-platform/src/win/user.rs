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
/// Ctrl or Alt is physically down.
pub fn ctrl_alt_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU};
    unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 || GetAsyncKeyState(VK_MENU.0 as i32) < 0 }
}

pub fn shift_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
    unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) < 0 }
}

/// Press keys together (Win+K, Win+P…): down in order, up in reverse.
pub fn chord(vks: &[u16]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY};
    let k = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 } },
    };
    let mut seq: Vec<INPUT> = vks.iter().map(|&v| k(v, false)).collect();
    seq.extend(vks.iter().rev().map(|&v| k(v, true)));
    unsafe {
        SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn open(target: &str, args: Option<&str>) {
    open_verb("open", target, args);
}

/// Start a program elevated (Windows asks first).
pub fn run_as_admin(target: &str) {
    open_verb("runas", target, None);
}

/// Start a program elevated with arguments (Windows asks first).
pub fn open_as_admin(target: &str, args: &str) {
    open_verb("runas", target, Some(args));
}

/// Open Explorer on the folder of `path`, with it selected.
pub fn show_in_folder(path: &str) {
    open("explorer.exe", Some(&format!("/select,\"{path}\"")));
}

fn open_verb(verb: &str, target: &str, args: Option<&str>) {
    let t = wide(target);
    let a = args.map(wide);
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(wide(verb).as_ptr()),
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


/// The account picture, as square RGBA (`size` px), if Windows has one.
/// Windows keeps it in `.accountpicture-ms` files (JPEG/PNG inside) under
/// the user's roaming profile; the biggest image inside is used.
pub fn account_picture(size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let appdata = std::env::var_os("APPDATA")?;
    let dir = std::path::PathBuf::from(appdata).join("Microsoft\\Windows\\AccountPictures");
    let newest = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("accountpicture-ms")))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())?;
    let bytes = std::fs::read(newest.path()).ok()?;
    let mut best: Option<image::DynamicImage> = None;
    // Find every embedded JPEG (FF D8 FF) or PNG and decode from there.
    let mut i = 0;
    while i + 8 < bytes.len() {
        let jpeg = bytes[i] == 0xFF && bytes[i + 1] == 0xD8 && bytes[i + 2] == 0xFF;
        let png = bytes[i..].starts_with(&[0x89, b'P', b'N', b'G']);
        if jpeg || png {
            if let Ok(img) = image::load_from_memory(&bytes[i..]) {
                if best.as_ref().is_none_or(|b| img.width() > b.width()) {
                    best = Some(img);
                }
            }
        }
        i += 1;
    }
    let img = best?;
    let s = img.width().min(img.height());
    let sq = img.crop_imm((img.width() - s) / 2, (img.height() - s) / 2, s, s).thumbnail(size, size).to_rgba8();
    Some((sq.width(), sq.height(), sq.into_raw()))
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Orion";

/// The command that starts Orion at sign-in: the guard next to this exe
/// (it starts orion.exe and puts the taskbar back after any exit).
fn startup_command() -> String {
    let me = std::env::current_exe().unwrap_or_default();
    let guard = me.with_file_name("orion-guard.exe");
    let exe = if guard.exists() { guard } else { me };
    format!("\"{}\"", exe.display())
}

/// Whether Orion starts with Windows (a value under HKCU\...\Run).
pub fn starts_with_windows() -> bool {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let (k, v) = (wide(RUN_KEY), wide(RUN_VALUE));
    let mut len = 0u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_SZ, None, None, Some(&mut len)).is_ok()
    }
}

/// Turn starting with Windows on or off. Per user; no admin rights needed.
pub fn set_starts_with_windows(on: bool) -> bool {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ,
    };
    let (k, v) = (wide(RUN_KEY), wide(RUN_VALUE));
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), None, KEY_SET_VALUE, &mut key).is_err() {
            return false;
        }
        let ok = if on {
            let cmd = wide(&startup_command());
            let bytes = std::slice::from_raw_parts(cmd.as_ptr() as *const u8, cmd.len() * 2);
            RegSetValueExW(key, PCWSTR(v.as_ptr()), None, REG_SZ, Some(bytes)).is_ok()
        } else {
            let r = RegDeleteValueW(key, PCWSTR(v.as_ptr()));
            r.is_ok() || r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND
        };
        let _ = RegCloseKey(key);
        ok
    }
}

/// Windows' own "app mode": true when apps are set to light.
pub fn apps_use_light() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let k: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0".encode_utf16().collect();
    let v: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut data: u32 = 0;
    let mut len = std::mem::size_of::<u32>() as u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_DWORD, None, Some(&mut data as *mut u32 as *mut _), Some(&mut len)).is_ok() && data == 1
    }
}

/// "Windows 11 24H2 (build 26100)", for feedback reports.
pub fn windows_version() -> String {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let read = |name: &str| -> Option<String> {
        let k = wide("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
        let v = wide(name);
        let mut buf = [0u16; 128];
        let mut len = (buf.len() * 2) as u32;
        unsafe {
            RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len)).ok().ok()?;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buf[..n]))
    };
    let build = read("CurrentBuild").unwrap_or_default();
    let disp = read("DisplayVersion").unwrap_or_default();
    let major = if build.parse::<u32>().unwrap_or(0) >= 22000 { "Windows 11" } else { "Windows 10" };
    format!("{major} {disp} (build {build})").replace("  ", " ")
}

/// Percent-encode for a URL query value.
pub fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

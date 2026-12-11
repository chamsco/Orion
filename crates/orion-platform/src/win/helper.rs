//! The admin helper: a small program that runs with administrator rights so
//! Orion also works over admin apps (an elevated PowerShell, installers).
//! Windows keeps a normal program from bringing admin windows forward and
//! from seeing keys typed into them; the helper does those two jobs for
//! Orion and nothing else.
//!
//! - Installed once, with one Windows prompt: it copies itself to
//!   `Program Files\Orion` (only admins can change files there, so nothing
//!   can swap it out) and adds a task that starts it at sign-in.
//! - Talks to Orion over a local pipe that only accepts `orion.exe`.
//! - Its keyboard hook is on only while Orion is connected and not in game
//!   mode; without Orion it sits idle.
use super::{apps, game, wide, winkey, RawHwnd};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId, PeekNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};

pub const TASK: &str = "Orion\\Admin helper";

fn pipe_name() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    format!("\\\\.\\pipe\\OrionHelper-{}", user.replace(['\\', '/'], "_"))
}

// ---------------------------------------------------------------- wire

fn key_word(k: winkey::SwitchKey) -> String {
    use winkey::SwitchKey as K;
    match k {
        K::Next => "next".into(),
        K::Prev => "prev".into(),
        K::Up => "up".into(),
        K::Down => "down".into(),
        K::Jump(n) => format!("jump{n}"),
        K::Close => "close".into(),
        K::Cancel => "cancel".into(),
        K::Commit => "commit".into(),
    }
}

fn word_key(w: &str) -> Option<winkey::SwitchKey> {
    use winkey::SwitchKey as K;
    Some(match w {
        "next" => K::Next,
        "prev" => K::Prev,
        "up" => K::Up,
        "down" => K::Down,
        "close" => K::Close,
        "cancel" => K::Cancel,
        "commit" => K::Commit,
        _ => K::Jump(w.strip_prefix("jump")?.parse().ok()?),
    })
}

/// Read whatever has arrived, without waiting. None: the other side is gone.
fn read_ready(h: HANDLE, buf: &mut Vec<u8>) -> Option<()> {
    let mut avail = 0u32;
    unsafe { PeekNamedPipe(h, None, 0, None, Some(&mut avail), None).ok()? };
    if avail > 0 {
        let mut tmp = vec![0u8; avail.min(8192) as usize];
        let mut got = 0u32;
        unsafe { ReadFile(h, Some(&mut tmp), Some(&mut got), None).ok()? };
        buf.extend_from_slice(&tmp[..got as usize]);
    }
    Some(())
}

fn write_line(h: HANDLE, line: &str) -> Option<()> {
    let b = format!("{line}\n");
    let mut put = 0u32;
    unsafe { WriteFile(h, Some(b.as_bytes()), Some(&mut put), None).ok()? };
    (put as usize == b.len()).then_some(())
}

fn lines(buf: &mut Vec<u8>) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(p) = buf.iter().position(|&c| c == b'\n') {
        let l: Vec<u8> = buf.drain(..=p).collect();
        out.push(String::from_utf8_lossy(&l[..l.len() - 1]).trim().to_string());
    }
    out
}

// ---------------------------------------------------------------- Orion's side

static CONNECTED: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);
static TAP: AtomicBool = AtomicBool::new(false);
static ALT: AtomicBool = AtomicBool::new(false);
static KEYS: Mutex<Vec<winkey::SwitchKey>> = Mutex::new(Vec::new());
static OUT: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// The hook state last asked for; sent again after a reconnect.
static WANT: Mutex<Option<(bool, bool, bool)>> = Mutex::new(None);

/// Keep looking for the helper (Orion's side). Cheap when it isn't there:
/// one attempt every two seconds.
pub fn connect_in_background() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("orion-helper-link".into()).spawn(|| loop {
        let name = wide(&pipe_name());
        let h = unsafe { CreateFileW(PCWSTR(name.as_ptr()), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) };
        let Ok(h) = h else {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };
        tracing::info!("admin helper connected");
        CONNECTED.store(true, Ordering::SeqCst);
        if let Some((on, w, t)) = *WANT.lock().unwrap() {
            OUT.lock().unwrap().insert(0, format!("hook {} {} {}", on as u8, w as u8, t as u8));
        }
        let mut buf = Vec::new();
        let ok = (|| -> Option<()> {
            loop {
                let out: Vec<String> = std::mem::take(&mut *OUT.lock().unwrap());
                for l in out {
                    write_line(h, &l)?;
                }
                read_ready(h, &mut buf)?;
                for l in lines(&mut buf) {
                    let mut it = l.split_whitespace();
                    match (it.next(), it.next()) {
                        (Some("tap"), _) => TAP.store(true, Ordering::SeqCst),
                        (Some("alt"), Some(v)) => ALT.store(v == "1", Ordering::SeqCst),
                        (Some("key"), Some(k)) => {
                            if let Some(k) = word_key(k) {
                                KEYS.lock().unwrap().push(k);
                            }
                        }
                        _ => {}
                    }
                }
                std::thread::sleep(Duration::from_millis(6));
            }
        })();
        let _ = ok;
        CONNECTED.store(false, Ordering::SeqCst);
        ALT.store(false, Ordering::SeqCst);
        unsafe {
            let _ = CloseHandle(h);
        }
        tracing::info!("admin helper gone");
        std::thread::sleep(Duration::from_secs(2));
    });
}

pub fn connected() -> bool {
    CONNECTED.load(Ordering::SeqCst)
}

pub(crate) fn send(line: String) {
    if connected() {
        OUT.lock().unwrap().push(line);
    }
}

/// Turn the helper's key hook on or off (off in game mode), and which jobs
/// it does: the Win key for Orion's Start, Alt+Tab for Orion's switcher.
pub fn set_hook(on: bool, win_key: bool, alt_tab: bool) {
    let want = (on, win_key, alt_tab);
    let mut w = WANT.lock().unwrap();
    if *w != Some(want) {
        *w = Some(want);
        send(format!("hook {} {} {}", on as u8, win_key as u8, alt_tab as u8));
    }
}

pub fn take_tap() -> bool {
    TAP.swap(false, Ordering::SeqCst)
}

pub fn take_switch() -> Vec<winkey::SwitchKey> {
    std::mem::take(&mut *KEYS.lock().unwrap())
}

pub fn alt_held() -> bool {
    ALT.load(Ordering::SeqCst)
}

/// Ask the helper to remove itself (task and copy) and quit.
pub fn ask_uninstall() {
    send("uninstall".into());
}

/// Start the helper's task (no prompt). False if Windows refused.
pub fn start_task() -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("schtasks")
        .args(["/Run", "/TN", TASK])
        .creation_flags(0x0800_0000) // no console window
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Install the helper: one Windows (UAC) prompt. `helper_exe` is the copy
/// next to orion.exe.
pub fn install_with_prompt(helper_exe: &str) {
    super::user::open_as_admin(helper_exe, "--install");
}

pub fn installed_path() -> std::path::PathBuf {
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into());
    std::path::Path::new(&pf).join("Orion").join("orion-helper.exe")
}

pub fn is_installed() -> bool {
    installed_path().is_file()
}

// ---------------------------------------------------------------- the helper itself

/// Copy ourselves to Program Files and add the sign-in task. Runs elevated.
pub fn install_self() -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    let dst = installed_path();
    if let Some(d) = dst.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if me != dst {
        // a running copy can't be overwritten, but it can be renamed away
        let old = dst.with_extension("exe.old");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(&dst, &old);
        if std::fs::copy(&me, &dst).is_err() {
            return false;
        }
    }
    let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Lets Orion work over admin apps.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>"{exe}"</Command></Exec></Actions>
</Task>"#,
        user = xml_escape(&user),
        exe = xml_escape(&dst.display().to_string())
    );
    let tmp = std::env::temp_dir().join("orion-helper-task.xml");
    // schtasks wants UTF-16 with a byte-order mark
    let mut bytes = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    if std::fs::write(&tmp, bytes).is_err() {
        return false;
    }
    let ok = schtasks(&["/Create", "/F", "/TN", TASK, "/XML", &tmp.display().to_string()]);
    let _ = std::fs::remove_file(&tmp);
    ok
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn schtasks(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("schtasks").args(args).creation_flags(0x0800_0000).status().map(|s| s.success()).unwrap_or(false)
}

/// Remove the task and mark our copy for deletion. Runs elevated.
pub fn uninstall_self() {
    let _ = schtasks(&["/Delete", "/F", "/TN", TASK]);
    let dst = installed_path();
    let old = dst.with_extension("exe.old");
    let _ = std::fs::remove_file(&old);
    let _ = std::fs::rename(&dst, &old);
}

/// Only Orion may talk to the helper: the client must be an `orion.exe`.
fn client_is_orion(h: HANDLE) -> bool {
    let mut pid = 0u32;
    if unsafe { GetNamedPipeClientProcessId(h, &mut pid) }.is_err() {
        return false;
    }
    game::exe_path_of_pid(pid)
        .and_then(|p| std::path::Path::new(&p).file_name().map(|f| f.to_string_lossy().to_lowercase()))
        .is_some_and(|f| f == "orion.exe")
}

/// The pipe may be opened by the signed-in user's normal (non-admin)
/// programs; the client check above narrows it to Orion.
fn pipe_security() -> Option<PSECURITY_DESCRIPTOR> {
    // SYSTEM and admins: all; interactive users: read+write; medium
    // integrity may write up to us.
    let sddl = wide("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)S:(ML;;NW;;;ME)");
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut sd, None).ok()? };
    Some(sd)
}

/// Serve Orion until asked to uninstall. Runs elevated.
pub fn serve() {
    let mut looks: HashMap<RawHwnd, apps::Shown> = HashMap::new();
    let name = wide(&pipe_name());
    loop {
        let sd = pipe_security();
        let sa = sd.map(|sd| SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() });
        let h = unsafe {
            CreateNamedPipeW(
                PCWSTR(name.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                8192,
                8192,
                0,
                sa.as_ref().map(|s| s as *const _),
            )
        };
        if let Some(sd) = sd {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(sd.0)));
            }
        }
        if h.is_invalid() {
            tracing::warn!("helper: pipe refused");
            std::thread::sleep(Duration::from_secs(5));
            continue;
        }
        let ok = unsafe { ConnectNamedPipe(h, None) }.is_ok() || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        if !ok || !client_is_orion(h) {
            unsafe {
                let _ = DisconnectNamedPipe(h);
                let _ = CloseHandle(h);
            }
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        tracing::info!("helper: Orion connected");
        let quit = session(h, &mut looks);
        winkey::uninstall();
        for (_, s) in looks.drain() {
            apps::put_back(s);
        }
        unsafe {
            let _ = DisconnectNamedPipe(h);
            let _ = CloseHandle(h);
        }
        tracing::info!("helper: Orion gone");
        if quit {
            return;
        }
    }
}

/// One connection. Returns true when asked to uninstall.
fn session(h: HANDLE, looks: &mut HashMap<RawHwnd, apps::Shown>) -> bool {
    let mut buf = Vec::new();
    let mut alt = false;
    let mut last_ping = Instant::now();
    loop {
        if read_ready(h, &mut buf).is_none() {
            return false;
        }
        for l in lines(&mut buf) {
            let mut it = l.split_whitespace();
            let cmd = it.next().unwrap_or("");
            let arg = |s: Option<&str>| s.and_then(|v| v.parse::<isize>().ok());
            match cmd {
                "hook" => {
                    let on = it.next() == Some("1");
                    let w = it.next() == Some("1");
                    let t = it.next() == Some("1");
                    winkey::set_modes(w, t);
                    if on && (w || t) {
                        winkey::install();
                    } else {
                        winkey::uninstall();
                    }
                }
                "focus" => {
                    if let Some(x) = arg(it.next()) {
                        apps::activate_here(x);
                    }
                }
                "min" => {
                    if let Some(x) = arg(it.next()) {
                        apps::minimize_here(x);
                    }
                }
                "look" => {
                    if let Some(x) = arg(it.next()) {
                        if let Some(old) = looks.remove(&x) {
                            apps::keep(old);
                        }
                        looks.insert(x, apps::show_for_look_here(x));
                    }
                }
                "back" => {
                    if let Some(s) = arg(it.next()).and_then(|x| looks.remove(&x)) {
                        apps::put_back(s);
                    }
                }
                "keep" => {
                    if let Some(s) = arg(it.next()).and_then(|x| looks.remove(&x)) {
                        apps::keep(s);
                    }
                }
                "uninstall" => {
                    uninstall_self();
                    return true;
                }
                _ => {}
            }
        }
        if winkey::installed() {
            if winkey::take_tap() && write_line(h, "tap").is_none() {
                return false;
            }
            for k in winkey::take_switch() {
                if write_line(h, &format!("key {}", key_word(k))).is_none() {
                    return false;
                }
            }
        }
        let a = winkey::alt_held();
        if a != alt {
            alt = a;
            if write_line(h, if a { "alt 1" } else { "alt 0" }).is_none() {
                return false;
            }
        }
        if last_ping.elapsed() > Duration::from_secs(1) {
            last_ping = Instant::now();
            if write_line(h, "ping").is_none() {
                return false;
            }
        }
        std::thread::sleep(Duration::from_millis(6));
    }
}

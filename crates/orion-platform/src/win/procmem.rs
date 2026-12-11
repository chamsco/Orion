//! Which apps use the most memory, for the memory card. Runs on its own
//! thread and only while the card is open. It reads each process with
//! PROCESS_QUERY_LIMITED_INFORMATION (what Task Manager uses); protected
//! processes simply refuse and are skipped. Processes are listed from a
//! snapshot first, so games and anti-cheat programs (`State::skip`) are
//! never opened at all. Game mode hides the card, so nothing here runs while
//! a game is in front.
use super::game::exe_path_of_pid;
use super::wide;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

#[derive(Debug, Clone, PartialEq)]
pub struct AppMem {
    /// Full path of the executable.
    pub exe: String,
    /// The program's own name (file description), else the file name.
    pub name: String,
    /// Private working set summed over the app's processes (Task Manager's
    /// "Memory" column).
    pub bytes: u64,
}

#[derive(Default)]
pub struct State {
    pub active: bool,
    /// Lowercase exe file names never to open (games, anti-cheat).
    pub skip: Vec<String>,
    pub rev: u64,
    pub top: Vec<AppMem>,
}

pub type Handle = Arc<Mutex<State>>;

pub fn spawn() -> Handle {
    let h: Handle = Arc::default();
    let s = h.clone();
    std::thread::Builder::new()
        .name("procmem".into())
        .spawn(move || {
            let mut names: HashMap<String, String> = HashMap::new();
            loop {
                let (active, skip) = {
                    let st = s.lock().unwrap();
                    (st.active, st.skip.clone())
                };
                if active {
                    let top = read_top(6, &skip, &mut names);
                    let mut st = s.lock().unwrap();
                    if st.top != top {
                        st.top = top;
                        st.rev += 1;
                    }
                    drop(st);
                    std::thread::sleep(Duration::from_millis(1500));
                } else {
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        })
        .ok();
    h
}

fn private_ws(pid: u32) -> Option<u64> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut c = PROCESS_MEMORY_COUNTERS_EX2 { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let ok = GetProcessMemoryInfo(h, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb).is_ok();
        let _ = CloseHandle(h);
        ok.then_some(if c.PrivateWorkingSetSize > 0 { c.PrivateWorkingSetSize } else { c.WorkingSetSize } as u64)
    }
}

/// (pid, lowercase exe file name) of every process, without opening any.
fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            out.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase()));
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Never opened: anti-cheat services and the games they watch.
const ALWAYS_SKIP: [&str; 6] = ["vgc.exe", "vgtray.exe", "valorant-win64-shipping.exe", "riotclientservices.exe", "easyanticheat.exe", "beservice.exe"];

fn read_top(n: usize, skip: &[String], names: &mut HashMap<String, String>) -> Vec<AppMem> {
    let me = std::process::id();
    let mut by_exe: HashMap<String, u64> = HashMap::new();
    for (pid, file) in processes() {
        if pid == 0 || pid == 4 || pid == me || ALWAYS_SKIP.contains(&file.as_str()) || skip.iter().any(|s| *s == file) {
            continue;
        }
        let Some(bytes) = private_ws(pid) else { continue };
        let Some(exe) = exe_path_of_pid(pid) else { continue };
        let low = exe.to_lowercase();
        // Windows itself: not something you can close from here
        if low.starts_with(r"c:\windows\system32\") && !low.ends_with("explorer.exe") {
            continue;
        }
        *by_exe.entry(exe).or_default() += bytes;
    }
    let mut v: Vec<(String, u64)> = by_exe.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v.truncate(n);
    v.into_iter()
        .map(|(exe, bytes)| {
            let name = names.entry(exe.clone()).or_insert_with(|| describe(&exe)).clone();
            AppMem { exe, name, bytes }
        })
        .collect()
}

/// The FileDescription from the exe's version info ("Discord", "Zen"),
/// else its file name without ".exe".
pub fn describe(exe: &str) -> String {
    let stem = std::path::Path::new(exe)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let path = wide(exe);
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), None);
        if size == 0 {
            return stem;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(PCWSTR(path.as_ptr()), None, size, data.as_mut_ptr() as _).is_err() {
            return stem;
        }
        // first language/code page in the translation table
        let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let q = wide(r"\VarFileInfo\Translation");
        let mut lang = (0x0409u16, 0x04b0u16);
        if VerQueryValueW(data.as_ptr() as _, PCWSTR(q.as_ptr()), &mut p, &mut len).as_bool() && len >= 4 && !p.is_null() {
            let t = p as *const u16;
            lang = (*t, *t.add(1));
        }
        let q = wide(&format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", lang.0, lang.1));
        if VerQueryValueW(data.as_ptr() as _, PCWSTR(q.as_ptr()), &mut p, &mut len).as_bool() && len > 1 && !p.is_null() {
            let s = std::slice::from_raw_parts(p as *const u16, len as usize);
            let s = String::from_utf16_lossy(s).trim_end_matches('\0').trim().to_string();
            // a few apps describe themselves with a sentence; keep it short
            if !s.is_empty() && s.len() <= 32 {
                return s;
            }
        }
    }
    stem
}

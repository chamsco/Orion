//! Small system readings for the islands: memory, and date/time text in the
//! user's own Windows locale (so a French system shows "jeu. 10").
use super::wide;
use windows::core::PCWSTR;
use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, TIME_FORMAT_FLAGS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Memory {
    pub percent: u8,
    pub used_bytes: u64,
    pub total_bytes: u64,
}

pub fn memory() -> Option<Memory> {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m).ok()? };
    Some(Memory {
        percent: m.dwMemoryLoad.min(100) as u8,
        used_bytes: m.ullTotalPhys.saturating_sub(m.ullAvailPhys),
        total_bytes: m.ullTotalPhys,
    })
}

/// Today's date with a Windows picture string, e.g. "ddd d" -> "jeu. 10",
/// "dddd d MMMM" -> "jeudi 10 décembre".
pub fn date_text(picture: &str) -> String {
    let pic = wide(picture);
    let mut buf = [0u16; 128];
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), Default::default(), None, PCWSTR(pic.as_ptr()), Some(&mut buf), PCWSTR::null()) };
    if n <= 1 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..(n as usize - 1)])
}

/// Any date with a picture string, e.g. (2026, 12, 1, "MMMM yyyy") ->
/// "décembre 2026".
pub fn format_date(y: i32, m: u32, d: u32, picture: &str) -> String {
    use windows::Win32::Foundation::SYSTEMTIME;
    let st = SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDay: d as u16, ..Default::default() };
    let pic = wide(picture);
    let mut buf = [0u16; 128];
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), Default::default(), Some(&st), PCWSTR(pic.as_ptr()), Some(&mut buf), PCWSTR::null()) };
    if n <= 1 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..(n as usize - 1)])
}

/// Current time with a picture string such as "HH:mm".
pub fn time_text(picture: &str) -> String {
    let pic = wide(picture);
    let mut buf = [0u16; 64];
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_FORMAT_FLAGS(0), None, PCWSTR(pic.as_ptr()), Some(&mut buf)) };
    if n <= 1 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..(n as usize - 1)])
}

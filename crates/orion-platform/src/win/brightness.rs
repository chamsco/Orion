//! Screen brightness. A monitor that speaks DDC/CI (most external ones) is
//! set through the monitor API; a laptop panel through WMI (run with
//! PowerShell, hidden, because WMI's COM calls are long and this is rare).
//! `None` when neither works (then no slider is shown).
use std::os::windows::process::CommandExt;
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};

const NO_WINDOW: u32 = 0x0800_0000;

fn with_monitors<T>(f: impl Fn(&PHYSICAL_MONITOR) -> Option<T>) -> Option<T> {
    unsafe {
        let hm = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut n = 0u32;
        GetNumberOfPhysicalMonitorsFromHMONITOR(hm, &mut n).ok()?;
        if n == 0 {
            return None;
        }
        let mut mons = vec![PHYSICAL_MONITOR::default(); n as usize];
        GetPhysicalMonitorsFromHMONITOR(hm, &mut mons).ok()?;
        let r = mons.iter().find_map(|m| f(m));
        let _ = DestroyPhysicalMonitors(&mons);
        r
    }
}

fn powershell(script: &str) -> Option<String> {
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(NO_WINDOW)
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// 0..=1, or None if this screen cannot be dimmed from here.
pub fn get() -> Option<f32> {
    let ddc = with_monitors(|m| unsafe {
        let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
        (GetMonitorBrightness(m.hPhysicalMonitor, &mut lo, &mut cur, &mut hi) != 0 && hi > lo).then(|| (cur.saturating_sub(lo)) as f32 / (hi - lo) as f32)
    });
    ddc.or_else(|| {
        powershell("(Get-CimInstance -Namespace root/wmi -ClassName WmiMonitorBrightness | Select-Object -First 1).CurrentBrightness")
            .and_then(|s| s.parse::<f32>().ok())
            .map(|p| (p / 100.0).clamp(0.0, 1.0))
    })
}

/// Set 0..=1; true if one of the two ways took it.
pub fn set(v: f32) -> bool {
    let v = v.clamp(0.0, 1.0);
    let ddc = with_monitors(|m| unsafe {
        let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
        if GetMonitorBrightness(m.hPhysicalMonitor, &mut lo, &mut cur, &mut hi) == 0 || hi <= lo {
            return None;
        }
        let target = lo + ((hi - lo) as f32 * v).round() as u32;
        (SetMonitorBrightness(m.hPhysicalMonitor, target) != 0).then_some(())
    });
    if ddc.is_some() {
        return true;
    }
    let pct = (v * 100.0).round() as u32;
    powershell(&format!("(Get-CimInstance -Namespace root/wmi -ClassName WmiMonitorBrightnessMethods | Select-Object -First 1).WmiSetBrightness(1,{pct}) | Out-Null")).is_some()
}

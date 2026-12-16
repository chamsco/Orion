//! What Orion itself costs: memory, CPU, handles, threads. One line in the
//! log every minute (`perf: ...`), so a slow week can be read back instead of
//! guessed. Reads only Orion's own process.
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount, GetProcessTimes};

const EVERY: Duration = Duration::from_secs(60);

struct Last {
    at: Instant,
    cpu_100ns: u64,
    peak_mb: f32,
}

static LAST: Mutex<Option<Last>> = Mutex::new(None);

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

/// Call about once a second; logs once a minute.
pub fn tick() {
    let mut g = LAST.lock().unwrap();
    let now = Instant::now();
    unsafe {
        let p = GetCurrentProcess();
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        if GetProcessTimes(p, &mut c, &mut e, &mut k, &mut u).is_err() {
            return;
        }
        let cpu = ft(k) + ft(u);
        let Some(last) = g.as_mut() else {
            *g = Some(Last { at: now, cpu_100ns: cpu, peak_mb: 0.0 });
            return;
        };
        let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let ok = GetProcessMemoryInfo(p, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb).is_ok();
        let ws = if ok { m.WorkingSetSize as f32 / 1048576.0 } else { 0.0 };
        last.peak_mb = last.peak_mb.max(ws);
        let dt = now.duration_since(last.at);
        if dt < EVERY {
            return;
        }
        // 100 ns units of CPU time over the wall time, as % of one core
        let cpu_pct = (cpu - last.cpu_100ns) as f64 / 1e7 / dt.as_secs_f64() * 100.0;
        let mut handles = 0u32;
        let _ = GetProcessHandleCount(p, &mut handles);
        tracing::info!(
            "perf: cpu {cpu_pct:.1}% of one core, memory {ws:.0} MB (peak {:.0} MB, private {:.0} MB), handles {handles}",
            last.peak_mb,
            m.PrivateUsage as f32 / 1048576.0
        );
        last.at = now;
        last.cpu_100ns = cpu;
    }
}

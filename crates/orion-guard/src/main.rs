//! Orion guard: starts `orion.exe`, and after *any* exit puts the taskbar back.
//! A crash restarts Orion; three crashes within a minute and the guard gives
//! up, leaving a normal desktop. `orion-guard --restore` is the manual fix.
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

const MAX_CRASHES: usize = 3;
const WINDOW: Duration = Duration::from_secs(60);

fn log(msg: &str) {
    let dir = orion_platform::state::log_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("guard.log")) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "[{t}] {msg}");
    }
    eprintln!("{msg}");
}

fn restore() {
    #[cfg(windows)]
    orion_platform::win::taskbar::restore();
    #[cfg(not(windows))]
    orion_platform::state::clear_marker();
}

fn orion_exe() -> PathBuf {
    let me = std::env::current_exe().unwrap_or_default();
    me.with_file_name(if cfg!(windows) { "orion.exe" } else { "orion" })
}

/// A frozen Orion (UI thread stuck) leaves the taskbar hidden and the bar
/// dead, so it is as bad as a crash: no heartbeat for this long and it is killed.
const HANG_AFTER_MS: u64 = 20_000;
/// Start-up gets time before the first beat is expected.
const START_GRACE: Duration = Duration::from_secs(45);

/// Runs Orion and waits for it, killing it if it stops beating.
fn run_watched(exe: &PathBuf, args: &[String]) -> std::io::Result<std::process::ExitStatus> {
    let mut child = Command::new(exe).args(args).env("ORION_GUARDED", "1").spawn()?;
    let started = Instant::now();
    // after sleep/resume the first look can see an old beat: need it stale
    // on three looks in a row
    let mut stale = 0;
    loop {
        if let Some(s) = child.try_wait()? {
            return Ok(s);
        }
        std::thread::sleep(Duration::from_secs(2));
        if started.elapsed() < START_GRACE {
            continue;
        }
        let hung = match orion_platform::state::beat_age_ms() {
            Some(age) => age > HANG_AFTER_MS,
            None => true,
        };
        stale = if hung { stale + 1 } else { 0 };
        if stale >= 3 {
            log("orion stopped responding; killing it");
            let _ = child.kill();
            let _ = child.wait();
            // a non-zero status so the caller counts it as a crash
            #[cfg(windows)]
            {
                use std::os::windows::process::ExitStatusExt;
                return Ok(std::process::ExitStatus::from_raw(0xDEAD));
            }
            #[cfg(not(windows))]
            {
                use std::os::unix::process::ExitStatusExt;
                return Ok(std::process::ExitStatus::from_raw(1 << 8));
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Claude Code's status line (the plan usage widget's data): quick, and
    // nothing else of the guard runs
    if args.iter().any(|a| a == orion_platform::claude_usage::FLAG) {
        orion_platform::claude_usage::hook_main();
        return;
    }
    if args.iter().any(|a| a == "--restore") {
        restore();
        log("manual restore done");
        return;
    }
    // One guard at a time: a second one would restore the taskbar under the
    // running Orion's feet.
    #[cfg(windows)]
    if !orion_platform::win::single_instance("Local\\OrionGuard") {
        log("guard already running");
        return;
    }
    // A previous run may have died with the guard: always start from a clean desktop.
    restore();

    let exe = orion_exe();
    let mut crashes: Vec<Instant> = Vec::new();
    loop {
        log(&format!("starting {}", exe.display()));
        orion_platform::state::clear_beat();
        let status = run_watched(&exe, &args);
        restore();
        // Orion's tray host is gone: apps put their icons back on Explorer's
        #[cfg(windows)]
        orion_platform::win::tray::announce();
        match status {
            Ok(s) if s.success() => {
                log("orion exited cleanly; guard done");
                return;
            }
            // Orion installed an update and wants to be started again.
            Ok(s) if s.code() == Some(75) => {
                log("orion restarting after an update");
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            Ok(s) => log(&format!("orion crashed: {s}")),
            Err(e) => {
                log(&format!("cannot start orion: {e}"));
                return;
            }
        }
        let now = Instant::now();
        crashes.retain(|t| now.duration_since(*t) < WINDOW);
        crashes.push(now);
        if crashes.len() >= MAX_CRASHES {
            log("too many crashes in a minute; giving up, desktop restored");
            std::process::exit(1);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

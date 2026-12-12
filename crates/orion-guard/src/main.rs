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
        let status = Command::new(&exe).args(&args).env("ORION_GUARDED", "1").status();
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

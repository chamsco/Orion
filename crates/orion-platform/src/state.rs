//! Crash-recovery state on disk. Written *before* Orion changes the taskbar,
//! read by the guard and by Orion's own next start so a crash never leaves a
//! hidden taskbar behind.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TaskbarMarker {
    /// Was the taskbar set to auto-hide before we touched it?
    pub prev_autohide: bool,
    pub pid: u32,
}

/// `%LOCALAPPDATA%\Orion` (logs and state); `~/.local/share/orion` elsewhere.
pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(p).join("Orion");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".local").join("share").join("orion")
}

pub fn log_dir() -> PathBuf {
    data_dir().join("logs")
}

fn marker_path() -> PathBuf {
    data_dir().join("state").join("taskbar_hidden.json")
}

pub fn write_marker(m: &TaskbarMarker) -> std::io::Result<()> {
    let p = marker_path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(p, serde_json::to_vec(m).map_err(std::io::Error::other)?)
}

pub fn read_marker() -> Option<TaskbarMarker> {
    serde_json::from_slice(&std::fs::read(marker_path()).ok()?).ok()
}

pub fn clear_marker() {
    let _ = std::fs::remove_file(marker_path());
}

fn beat_path() -> PathBuf {
    data_dir().join("state").join("heartbeat")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Orion calls this about once a second from its UI thread. A frozen UI
/// stops it, which is how the guard knows Orion hangs (not only crashes).
pub fn beat() {
    let p = beat_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, now_ms().to_string());
}

/// Milliseconds since the last beat; None if there is none yet.
pub fn beat_age_ms() -> Option<u64> {
    let t: u64 = std::fs::read_to_string(beat_path()).ok()?.trim().parse().ok()?;
    Some(now_ms().saturating_sub(t))
}

pub fn clear_beat() {
    let _ = std::fs::remove_file(beat_path());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_round_trip() {
        let dir = std::env::temp_dir().join(format!("orion-test-{}", std::process::id()));
        // SAFETY: single-threaded test that owns this variable.
        unsafe { std::env::set_var("LOCALAPPDATA", &dir) };
        assert_eq!(read_marker(), None);
        let m = TaskbarMarker { prev_autohide: true, pid: 7 };
        write_marker(&m).unwrap();
        assert_eq!(read_marker(), Some(m));
        clear_marker();
        assert_eq!(read_marker(), None);
        assert_eq!(beat_age_ms(), None);
        beat();
        assert!(beat_age_ms().unwrap() < 5_000);
        clear_beat();
        assert_eq!(beat_age_ms(), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}

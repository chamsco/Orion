//! The plan usage widget's data. Claude Code runs a "status line" command
//! after each reply and passes it the session's rate limits; Orion's guard
//! (`orion-guard --claude-statusline`) is that command. It saves the numbers
//! for the widget, then runs the status line you had before (if any) so
//! Claude Code looks the same.
use orion_core::usage::{self, Days, Usage};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const FLAG: &str = "--claude-statusline";

fn usage_path() -> PathBuf {
    crate::state::data_dir().join("claude-usage.json")
}
fn days_path() -> PathBuf {
    crate::state::data_dir().join("claude-usage-days.json")
}
fn prev_path() -> PathBuf {
    crate::state::data_dir().join("claude-statusline-before.json")
}

fn claude_settings() -> PathBuf {
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return PathBuf::from(d).join("settings.json");
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    home.join(".claude").join("settings.json")
}

/// The latest numbers and the per-day history, if Claude Code has reported.
pub fn load() -> Option<(Usage, Days)> {
    let u: Usage = serde_json::from_slice(&std::fs::read(usage_path()).ok()?).ok()?;
    let days: Days = std::fs::read(days_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    Some((u, days))
}

/// The guard's status line mode: save, then print a line for Claude Code.
pub fn hook_main() {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let v: serde_json::Value = serde_json::from_str(&input).unwrap_or(serde_json::Value::Null);
    let now = chrono::Local::now();
    let u = usage::from_statusline(&v, now.timestamp());
    if u.week.is_some() || u.session.is_some() {
        let _ = std::fs::create_dir_all(crate::state::data_dir());
        if let Ok(b) = serde_json::to_vec(&u) {
            let _ = std::fs::write(usage_path(), b);
        }
        if let Some(w) = u.week {
            let mut days: Days = std::fs::read(days_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            usage::record(&mut days, now.date_naive(), w);
            if let Ok(b) = serde_json::to_vec(&days) {
                let _ = std::fs::write(days_path(), b);
            }
        }
    }
    // the status line you had before Orion, as it was
    let before = std::fs::read(prev_path()).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    if let Some(cmd) = before.as_ref().and_then(|b| b.get("command")).and_then(|c| c.as_str()) {
        if let Some(out) = run_shell(cmd, &input) {
            let _ = std::io::stdout().write_all(&out);
            return;
        }
    }
    let mut line = String::new();
    if !u.model.is_empty() {
        line.push_str(&format!("[{}] ", u.model));
    }
    if let Some(s) = u.session {
        line.push_str(&format!("session {s:.0}%"));
    }
    if let Some(w) = u.week {
        line.push_str(&format!("{}week {w:.0}%", if u.session.is_some() { " · " } else { "" }));
    }
    println!("{line}");
}

/// Run a command line the way Claude Code would (Git Bash if it is there,
/// else cmd), feeding it the same input.
fn run_shell(cmd: &str, input: &str) -> Option<Vec<u8>> {
    use std::process::{Command, Stdio};
    let tries: [(&str, &[&str]); 2] = [("bash", &["-c"]), ("cmd", &["/C"])];
    for (sh, pre) in tries {
        let child = Command::new(sh).args(pre).arg(cmd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
        let Ok(mut child) = child else { continue };
        if let Some(mut si) = child.stdin.take() {
            let _ = si.write_all(input.as_bytes());
        }
        if let Ok(o) = child.wait_with_output() {
            return Some(o.stdout);
        }
    }
    None
}

fn our_command(guard: &Path) -> String {
    format!("\"{}\" {FLAG}", guard.display().to_string().replace('\\', "/"))
}

/// Orion's status line is the one Claude Code runs.
pub fn connected() -> bool {
    std::fs::read(claude_settings())
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("statusLine")?.get("command")?.as_str().map(|c| c.contains(FLAG)))
        .unwrap_or(false)
}

/// Make Orion's guard Claude Code's status line, keeping the old one (it
/// still runs, and comes back on disconnect). A settings file that can't be
/// read is left alone.
pub fn connect(guard: &Path) -> Result<(), String> {
    let path = claude_settings();
    let mut v: serde_json::Value = match std::fs::read(&path) {
        Ok(b) => serde_json::from_slice(&b).map_err(|_| "Claude Code's settings.json could not be read, so it was left as it is.".to_string())?,
        Err(_) => serde_json::json!({}),
    };
    let Some(obj) = v.as_object_mut() else { return Err("Claude Code's settings.json is not what Orion expected.".into()) };
    if let Some(old) = obj.get("statusLine") {
        let ours = old.get("command").and_then(|c| c.as_str()).is_some_and(|c| c.contains(FLAG));
        if !ours {
            let _ = std::fs::create_dir_all(crate::state::data_dir());
            let _ = std::fs::write(prev_path(), serde_json::to_vec_pretty(old).unwrap_or_default());
        }
    }
    obj.insert("statusLine".into(), serde_json::json!({ "type": "command", "command": our_command(guard), "padding": 0 }));
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if path.exists() {
        let _ = std::fs::copy(&path, path.with_extension("json.orion-backup"));
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&v).unwrap_or_default()).map_err(|e| format!("Could not save Claude Code's settings: {e}"))
}

/// Put back the status line you had before.
pub fn disconnect() -> Result<(), String> {
    let path = claude_settings();
    let Ok(b) = std::fs::read(&path) else { return Ok(()) };
    let mut v: serde_json::Value = serde_json::from_slice(&b).map_err(|_| "Claude Code's settings.json could not be read.".to_string())?;
    let Some(obj) = v.as_object_mut() else { return Ok(()) };
    let ours = obj.get("statusLine").and_then(|s| s.get("command")).and_then(|c| c.as_str()).is_some_and(|c| c.contains(FLAG));
    if !ours {
        return Ok(());
    }
    match std::fs::read(prev_path()).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) {
        Some(old) => {
            obj.insert("statusLine".into(), old);
        }
        None => {
            obj.remove("statusLine");
        }
    }
    let _ = std::fs::remove_file(prev_path());
    std::fs::write(&path, serde_json::to_vec_pretty(&v).unwrap_or_default()).map_err(|e| format!("Could not save Claude Code's settings: {e}"))
}

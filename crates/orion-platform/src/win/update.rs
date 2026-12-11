//! In-app updates from the project's GitHub Releases.
//!
//! A release carries `orion.exe` and `orion-guard.exe` as assets. Orion
//! asks GitHub for the latest release now and then; when it is newer, both
//! files are downloaded into `%LOCALAPPDATA%\Orion\update\` (sizes checked)
//! and the bar offers a restart. Installing renames the running exes to
//! `*.exe.old` (Windows allows renaming a running program), copies the new
//! ones in, and Orion exits with `RESTART_CODE`, so the guard starts the new
//! `orion.exe`. The `.old` files are removed at the next start.
use serde::Deserialize;
use std::path::PathBuf;
use windows::core::HSTRING;
use windows::Foundation::Uri;
use windows::Storage::Streams::DataReader;
use windows::Web::Http::HttpClient;

pub const REPO: &str = "chamsco/orion";
/// Exit code that tells the guard "start me again" rather than "I crashed".
pub const RESTART_CODE: i32 = 75;
const FILES: [&str; 2] = ["orion.exe", "orion-guard.exe"];
/// Shipped from 0.12 on; older releases don't have it. The copy next to
/// orion.exe is the installer: the running helper lives in Program Files and
/// is refreshed with Settings → Windows → Reinstall.
const OPTIONAL: [&str; 1] = ["orion-helper.exe"];

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    /// (file name, download address, size in bytes)
    pub assets: Vec<(String, String, u64)>,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

fn client() -> windows::core::Result<HttpClient> {
    let c = HttpClient::new()?;
    let h = c.DefaultRequestHeaders()?;
    // GitHub's API refuses requests without a User-Agent.
    h.UserAgent()?.TryParseAdd(&HSTRING::from("Orion-updater"))?;
    h.TryAppendWithoutValidation(&HSTRING::from("Accept"), &HSTRING::from("application/vnd.github+json"))?;
    Ok(c)
}

fn get_bytes(url: &str) -> windows::core::Result<Vec<u8>> {
    let uri = Uri::CreateUri(&HSTRING::from(url))?;
    let buf = client()?.GetBufferAsync(&uri)?.join()?;
    let n = buf.Length()? as usize;
    let r = DataReader::FromBuffer(&buf)?;
    let mut v = vec![0u8; n];
    r.ReadBytes(&mut v)?;
    Ok(v)
}

/// "v0.7.1" / "0.7.1" -> [0, 7, 1]
fn parts(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).take(3).map(|p| p.parse().unwrap_or(0)).collect()
}

/// Is `a` newer than `b`?
pub fn newer(a: &str, b: &str) -> bool {
    parts(a) > parts(b)
}

/// What GitHub says about the latest release.
pub enum Latest {
    Found(Release),
    /// No release published yet.
    None,
    /// No answer (offline, GitHub down, rate limit).
    Unreachable,
}

/// The latest published release.
pub fn latest() -> Latest {
    let get = || -> windows::core::Result<(u16, String)> {
        let uri = Uri::CreateUri(&HSTRING::from(format!("https://api.github.com/repos/{REPO}/releases/latest")))?;
        let resp = client()?.GetAsync(&uri)?.join()?;
        let code = resp.StatusCode()?.0 as u16;
        let body = resp.Content()?.ReadAsStringAsync()?.join()?.to_string_lossy();
        Ok((code, body))
    };
    match get() {
        Ok((404, _)) => Latest::None,
        Ok((200, text)) => match serde_json::from_str::<GhRelease>(&text) {
            Ok(r) if !r.draft && !r.prerelease => Latest::Found(Release {
                version: r.tag_name.trim_start_matches(['v', 'V']).to_string(),
                notes: r.body.unwrap_or_default(),
                assets: r.assets.into_iter().map(|a| (a.name, a.browser_download_url, a.size)).collect(),
            }),
            Ok(_) => Latest::None,
            Err(_) => Latest::Unreachable,
        },
        _ => Latest::Unreachable,
    }
}

fn update_dir() -> PathBuf {
    crate::state::data_dir().join("update")
}

/// Download both programs of `rel`. Returns false if anything is missing or
/// the wrong size; nothing half-downloaded is ever marked ready.
pub fn download(rel: &Release) -> bool {
    let dir = update_dir();
    let _ = std::fs::remove_dir_all(&dir);
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    for name in FILES {
        let Some((_, url, size)) = rel.assets.iter().find(|a| a.0.eq_ignore_ascii_case(name)) else {
            tracing::warn!("update {}: no {name} in the release", rel.version);
            return false;
        };
        let Ok(bytes) = get_bytes(url) else {
            tracing::warn!("update {}: download of {name} failed", rel.version);
            return false;
        };
        if bytes.len() as u64 != *size || bytes.len() < 1024 || &bytes[..2] != b"MZ" {
            tracing::warn!("update {}: {name} is not the expected file", rel.version);
            return false;
        }
        if std::fs::write(dir.join(name), &bytes).is_err() {
            return false;
        }
    }
    for name in OPTIONAL {
        let Some((_, url, size)) = rel.assets.iter().find(|a| a.0.eq_ignore_ascii_case(name)) else { continue };
        match get_bytes(url) {
            Ok(bytes) if bytes.len() as u64 == *size && bytes.len() >= 1024 && &bytes[..2] == b"MZ" => {
                let _ = std::fs::write(dir.join(name), &bytes);
            }
            _ => tracing::warn!("update {}: {name} skipped", rel.version),
        }
    }
    std::fs::write(dir.join("version"), &rel.version).is_ok()
}

/// The version downloaded and ready to install, if any.
pub fn pending() -> Option<String> {
    let dir = update_dir();
    if FILES.iter().all(|f| dir.join(f).is_file()) {
        std::fs::read_to_string(dir.join("version")).ok().map(|v| v.trim().to_string())
    } else {
        None
    }
}

/// Put the downloaded programs in place of the running ones. On any
/// failure the old files are put back and false is returned.
pub fn install() -> bool {
    let Some(here) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) else { return false };
    let dir = update_dir();
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
    let undo = |done: &[(PathBuf, PathBuf)]| {
        for (cur, old) in done.iter().rev() {
            let _ = std::fs::remove_file(cur);
            let _ = std::fs::rename(old, cur);
        }
    };
    for name in FILES {
        let cur = here.join(name);
        let old = here.join(format!("{name}.old"));
        let _ = std::fs::remove_file(&old);
        if cur.exists() && std::fs::rename(&cur, &old).is_err() {
            undo(&done);
            return false;
        }
        done.push((cur.clone(), old));
        if std::fs::copy(dir.join(name), &cur).is_err() {
            undo(&done);
            return false;
        }
    }
    for name in OPTIONAL {
        let new = dir.join(name);
        if new.is_file() {
            let cur = here.join(name);
            let old = here.join(format!("{name}.old"));
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(&cur, &old);
            let _ = std::fs::copy(&new, &cur);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    tracing::info!("update installed");
    true
}

/// Remove the `.old` programs left by the last update.
pub fn cleanup() {
    if let Some(here) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        for name in FILES.iter().chain(OPTIONAL.iter()) {
            let _ = std::fs::remove_file(here.join(format!("{name}.old")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::newer;
    #[test]
    fn versions() {
        assert!(newer("v0.7.1", "0.7.0"));
        assert!(newer("0.10.0", "0.9.9"));
        assert!(!newer("0.7.0", "0.7.0"));
        assert!(!newer("v0.6.9", "0.7.0"));
    }
}

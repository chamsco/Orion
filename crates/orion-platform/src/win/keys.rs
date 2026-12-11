//! API keys for AI chat, sealed with Windows (DPAPI, this user on this PC
//! only) in `%LOCALAPPDATA%\Orion\keys.bin`. Never written to the config or
//! the logs.
use std::collections::BTreeMap;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN};

fn path() -> std::path::PathBuf {
    crate::state::data_dir().join("keys.bin")
}

fn seal(data: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(v)
    }
}

fn open(data: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(v)
    }
}

fn load() -> BTreeMap<String, String> {
    std::fs::read(path())
        .ok()
        .and_then(|b| open(&b))
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The key for "anthropic" or "openai", if one is set.
pub fn get(service: &str) -> Option<String> {
    load().remove(service).filter(|k| !k.is_empty())
}

pub fn has(service: &str) -> bool {
    get(service).is_some()
}

/// Set (or with "" remove) a key.
pub fn set(service: &str, key: &str) -> bool {
    let mut all = load();
    if key.trim().is_empty() {
        all.remove(service);
    } else {
        all.insert(service.to_string(), key.trim().to_string());
    }
    let Ok(json) = serde_json::to_vec(&all) else { return false };
    let Some(sealed) = seal(&json) else { return false };
    let _ = std::fs::create_dir_all(crate::state::data_dir());
    std::fs::write(path(), sealed).is_ok()
}

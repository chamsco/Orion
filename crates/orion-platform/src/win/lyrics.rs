//! Synced lyrics from LRCLIB (lrclib.net, free, no key). Only the song's
//! title, artist and length are sent. Results are kept in memory per song.
use orion_core::lrc;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use windows::core::HSTRING;
use windows::Foundation::Uri;
use windows::Web::Http::HttpClient;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

/// (title, artist)
pub type Key = (String, String);

#[derive(Default)]
pub struct State {
    /// The song these lines are for.
    pub key: Key,
    pub lines: Arc<Vec<(u64, String)>>,
    pub rev: u64,
}

pub struct Handle {
    pub state: Arc<Mutex<State>>,
    tx: Sender<(Key, u64)>,
}

impl Handle {
    /// Ask for a song's lyrics (`duration_ms` may be 0).
    pub fn want(&self, title: &str, artist: &str, duration_ms: u64) {
        let _ = self.tx.send(((title.to_string(), artist.to_string()), duration_ms));
    }
}

#[derive(Deserialize)]
struct Hit {
    #[serde(rename = "syncedLyrics")]
    synced: Option<String>,
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn get(url: &str) -> Option<(u16, String)> {
    let run = || -> windows::core::Result<(u16, String)> {
        let c = HttpClient::new()?;
        c.DefaultRequestHeaders()?.UserAgent()?.TryParseAdd(&HSTRING::from("Orion (https://github.com/chamsco/orion)"))?;
        let resp = c.GetAsync(&Uri::CreateUri(&HSTRING::from(url))?)?.join()?;
        let code = resp.StatusCode()?.0 as u16;
        let body = resp.Content()?.ReadAsStringAsync()?.join()?.to_string_lossy();
        Ok((code, body))
    };
    run().ok()
}

fn fetch(key: &Key, duration_ms: u64) -> Vec<(u64, String)> {
    let (t, a) = (encode(&key.0), encode(&key.1));
    let mut url = format!("https://lrclib.net/api/get?track_name={t}&artist_name={a}");
    if duration_ms > 0 {
        url += &format!("&duration={}", (duration_ms + 500) / 1000);
    }
    if let Some((200, body)) = get(&url) {
        if let Ok(Hit { synced: Some(s) }) = serde_json::from_str::<Hit>(&body) {
            return lrc::parse(&s);
        }
    }
    // not found as is: the first search hit that has synced lines
    if let Some((200, body)) = get(&format!("https://lrclib.net/api/search?track_name={t}&artist_name={a}")) {
        if let Ok(hits) = serde_json::from_str::<Vec<Hit>>(&body) {
            if let Some(s) = hits.into_iter().find_map(|h| h.synced) {
                return lrc::parse(&s);
            }
        }
    }
    Vec::new()
}

pub fn spawn() -> Handle {
    let state = Arc::new(Mutex::new(State::default()));
    let (tx, rx) = channel::<(Key, u64)>();
    let st = state.clone();
    let _ = std::thread::Builder::new().name("orion-lyrics".into()).spawn(move || {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        let mut cache: HashMap<Key, Arc<Vec<(u64, String)>>> = HashMap::new();
        while let Ok((mut key, mut dur)) = rx.recv() {
            // only the latest request matters
            while let Ok((k, d)) = rx.try_recv() {
                key = k;
                dur = d;
            }
            if st.lock().unwrap().key == key {
                continue;
            }
            let lines = match cache.get(&key) {
                Some(l) => l.clone(),
                None => {
                    let l = Arc::new(fetch(&key, dur));
                    tracing::info!("lyrics: {} synced lines", l.len());
                    cache.insert(key.clone(), l.clone());
                    l
                }
            };
            let mut s = st.lock().unwrap();
            s.key = key;
            s.lines = lines;
            s.rev += 1;
        }
    });
    Handle { state, tx }
}

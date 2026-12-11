//! Calendar events from secret iCal addresses (Google, Outlook, iCloud...).
//! Fetched on a thread every 15 minutes, and at once when the list changes.
//! Only the addresses you added are contacted.
use orion_core::ical::{self, Event};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Foundation::Uri;
use windows::Web::Http::HttpClient;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

const EVERY: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub struct State {
    pub links: Vec<String>,
    /// Bumped whenever `events` changes.
    pub rev: u64,
    pub events: Vec<Event>,
}

pub type Handle = Arc<Mutex<State>>;

pub fn spawn(links: &[String]) -> Handle {
    let h: Handle = Arc::new(Mutex::new(State { links: links.to_vec(), ..Default::default() }));
    let s = h.clone();
    std::thread::Builder::new().name("calendar".into()).spawn(move || worker(s)).ok();
    h
}

fn get(url: &str) -> windows::core::Result<String> {
    let c = HttpClient::new()?;
    let uri = Uri::CreateUri(&HSTRING::from(url))?;
    Ok(c.GetStringAsync(&uri)?.join()?.to_string_lossy())
}

fn worker(st: Handle) {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let mut asked: Vec<String> = Vec::new();
    let mut next = Instant::now();
    loop {
        let links = st.lock().unwrap().links.clone();
        if links != asked {
            asked = links.clone();
            next = Instant::now();
        }
        if Instant::now() >= next {
            next = Instant::now() + EVERY;
            let mut all = Vec::new();
            let mut failed = false;
            for l in &links {
                let url = match l.strip_prefix("webcal://") {
                    Some(rest) => format!("https://{rest}"),
                    None => l.clone(),
                };
                match get(&url) {
                    Ok(text) => all.extend(ical::parse(&text)),
                    Err(e) => {
                        // never log the address: it is a secret link
                        tracing::warn!("calendar fetch failed: {e}");
                        failed = true;
                    }
                }
            }
            if failed {
                // try again sooner, keep what we had for the failed ones
                next = Instant::now() + Duration::from_secs(120);
            }
            let mut s = st.lock().unwrap();
            if s.links == links && (!failed || !all.is_empty() || links.is_empty()) && s.events != all {
                s.events = all;
                s.rev += 1;
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

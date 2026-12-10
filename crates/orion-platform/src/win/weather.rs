//! Current weather for a typed town, from Open-Meteo (free, no key). The
//! town is geocoded once; the forecast refreshes every 15 minutes. Only the
//! town name and its coordinates leave the machine.
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Foundation::Uri;
use windows::Web::Http::HttpClient;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sky {
    #[default]
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Storm,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Weather {
    pub town: String,
    pub temp: i32,
    pub sky: Sky,
    pub is_day: bool,
}

/// Shared between UI and worker: the UI writes the wanted town, the worker
/// writes the result.
#[derive(Debug, Default)]
pub struct State {
    pub town: String,
    pub fahrenheit: bool,
    pub current: Option<Weather>,
}

pub fn spawn(town: &str, fahrenheit: bool) -> Arc<Mutex<State>> {
    let st = Arc::new(Mutex::new(State { town: town.to_string(), fahrenheit, current: None }));
    let s = st.clone();
    let _ = std::thread::Builder::new().name("orion-weather".into()).spawn(move || worker(s));
    st
}

pub fn sky_of(code: i32) -> Sky {
    match code {
        0 | 1 => Sky::Clear,
        2 => Sky::PartlyCloudy,
        3 => Sky::Cloudy,
        45 | 48 => Sky::Fog,
        51..=67 | 80..=82 => Sky::Rain,
        71..=77 | 85 | 86 => Sky::Snow,
        95..=99 => Sky::Storm,
        _ => Sky::Cloudy,
    }
}

fn get(url: &str) -> windows::core::Result<String> {
    let c = HttpClient::new()?;
    let uri = Uri::CreateUri(&HSTRING::from(url))?;
    Ok(c.GetStringAsync(&uri)?.join()?.to_string_lossy())
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(Deserialize)]
struct Geo {
    results: Option<Vec<Place>>,
}
#[derive(Deserialize)]
struct Place {
    name: String,
    latitude: f64,
    longitude: f64,
}
#[derive(Deserialize)]
struct Forecast {
    current: Current,
}
#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    weather_code: i32,
    is_day: i32,
}

fn worker(st: Arc<Mutex<State>>) {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let mut place: Option<(String, Place)> = None;
    let mut next = Instant::now();
    let mut asked = (String::new(), false);
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let (town, f) = {
            let s = st.lock().unwrap();
            (s.town.trim().to_string(), s.fahrenheit)
        };
        if town.is_empty() {
            st.lock().unwrap().current = None;
            continue;
        }
        if (town.clone(), f) != asked {
            asked = (town.clone(), f);
            next = Instant::now();
        }
        if Instant::now() < next {
            continue;
        }
        next = Instant::now() + Duration::from_secs(15 * 60);
        if place.as_ref().map(|(t, _)| t != &town).unwrap_or(true) {
            let url = format!("https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&format=json", encode(&town));
            match get(&url).map(|s| serde_json::from_str::<Geo>(&s)) {
                Ok(Ok(g)) => match g.results.and_then(|r| r.into_iter().next()) {
                    Some(p) => place = Some((town.clone(), p)),
                    None => {
                        tracing::warn!("weather: town {town:?} not found");
                        continue;
                    }
                },
                Ok(Err(e)) => {
                    tracing::warn!("weather: bad geocoding reply: {e}");
                    next = Instant::now() + Duration::from_secs(120);
                    continue;
                }
                Err(e) => {
                    tracing::warn!("weather: geocoding failed: {e}");
                    next = Instant::now() + Duration::from_secs(120);
                    continue;
                }
            }
        }
        let Some((_, p)) = &place else { continue };
        let unit = if f { "&temperature_unit=fahrenheit" } else { "" };
        let url = format!(
            "https://api.open-meteo.com/v1/forecast?latitude={:.3}&longitude={:.3}&current=temperature_2m,weather_code,is_day{unit}",
            p.latitude, p.longitude
        );
        match get(&url).map(|s| serde_json::from_str::<Forecast>(&s)) {
            Ok(Ok(fc)) => {
                let w = Weather {
                    town: p.name.clone(),
                    temp: fc.current.temperature_2m.round() as i32,
                    sky: sky_of(fc.current.weather_code),
                    is_day: fc.current.is_day != 0,
                };
                tracing::info!("weather: {w:?}");
                st.lock().unwrap().current = Some(w);
            }
            Ok(Err(e)) => {
                tracing::warn!("weather: bad forecast reply: {e}");
                next = Instant::now() + Duration::from_secs(120);
            }
            Err(e) => {
                tracing::warn!("weather: forecast failed: {e}");
                next = Instant::now() + Duration::from_secs(120);
            }
        }
    }
}

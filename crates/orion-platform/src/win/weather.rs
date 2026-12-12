//! Current weather for a typed town, from Open-Meteo (free, no key). The
//! town is geocoded once (or, left empty, guessed from the internet address
//! by GeoJS); the forecast refreshes every 15 minutes. Only the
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
    /// WMO weather code, for the words ("Partly cloudy")
    pub code: i32,
    pub feels: i32,
    pub humidity: i32,
    pub dew: i32,
    pub wind: i32,
    pub wind_dir: i32,
    pub gusts: i32,
    pub pressure: i32,
    pub cloud: i32,
    /// km
    pub visibility: f32,
    pub uv: f32,
    /// the next hours: (hour 0-23, temp, sky, is_day)
    pub hours: Vec<(u32, i32, Sky, bool)>,
    /// the next days: (weekday 0 = Monday, min, max, sky, rain chance %)
    pub days: Vec<(u32, i32, i32, Sky, i32)>,
    pub rain_chance: i32,
    /// mm today
    pub rain_today: f32,
    /// "08:34"
    pub sunrise: String,
    pub sunset: String,
}

/// Words for a WMO code.
pub fn words_of(code: i32) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51 | 53 | 55 => "Drizzle",
        56 | 57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        66 | 67 => "Freezing rain",
        71 => "Light snow",
        73 => "Snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80 | 81 => "Showers",
        82 => "Heavy showers",
        85 | 86 => "Snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm with hail",
        _ => "Cloudy",
    }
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

fn get_windows(url: &str) -> windows::core::Result<String> {
    let c = HttpClient::new()?;
    let uri = Uri::CreateUri(&HSTRING::from(url))?;
    Ok(c.GetStringAsync(&uri)?.join()?.to_string_lossy())
}

/// Orion's own TLS (rustls, bundled roots): used when Windows' connection
/// fails, e.g. 0x80072F8F (secure channel error) seen with Open-Meteo.
fn get_own(url: &str) -> Result<String, String> {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .user_agent("Orion")
        .build()
        .get(url)
        .call()
        .map_err(|e| e.to_string())?
        .into_string()
        .map_err(|e| e.to_string())
}

/// Windows first; on failure the own TLS stack. Once the own stack has
/// worked, stick with it for this run.
fn get(url: &str) -> Result<String, String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static OWN: AtomicBool = AtomicBool::new(false);
    if !OWN.load(Ordering::Relaxed) {
        match get_windows(url) {
            Ok(s) => return Ok(s),
            Err(e) => tracing::warn!("weather: Windows connection failed ({e}), trying Orion's own"),
        }
    }
    let r = get_own(url);
    if r.is_ok() && !OWN.swap(true, Ordering::Relaxed) {
        tracing::info!("weather: using Orion's own connection from now on");
    }
    r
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
struct IpGeo {
    city: Option<String>,
    #[serde(default)]
    latitude: String,
    #[serde(default)]
    longitude: String,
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
    #[serde(default)]
    hourly: Option<Hourly>,
    #[serde(default)]
    daily: Option<Daily>,
}
#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    weather_code: i32,
    is_day: i32,
    #[serde(default)]
    apparent_temperature: f64,
    #[serde(default)]
    relative_humidity_2m: f64,
    #[serde(default)]
    dew_point_2m: f64,
    #[serde(default)]
    wind_speed_10m: f64,
    #[serde(default)]
    wind_direction_10m: f64,
    #[serde(default)]
    wind_gusts_10m: f64,
    #[serde(default)]
    pressure_msl: f64,
    #[serde(default)]
    cloud_cover: f64,
    #[serde(default)]
    visibility: f64,
    #[serde(default)]
    uv_index: f64,
}
#[derive(Deserialize, Default)]
struct Hourly {
    time: Vec<String>,
    temperature_2m: Vec<f64>,
    weather_code: Vec<i32>,
    is_day: Vec<i32>,
}
#[derive(Deserialize, Default)]
struct Daily {
    time: Vec<String>,
    weather_code: Vec<i32>,
    temperature_2m_max: Vec<f64>,
    temperature_2m_min: Vec<f64>,
    #[serde(default)]
    precipitation_probability_max: Vec<Option<f64>>,
    #[serde(default)]
    precipitation_sum: Vec<Option<f64>>,
    #[serde(default)]
    sunrise: Vec<String>,
    #[serde(default)]
    sunset: Vec<String>,
}

/// "2026-12-11T18:00" -> 18
fn hour_of(t: &str) -> u32 {
    t.split('T').nth(1).and_then(|h| h.get(..2)).and_then(|h| h.parse().ok()).unwrap_or(0)
}

/// "2026-12-11" -> weekday, Monday = 0
fn weekday_of(d: &str) -> u32 {
    use chrono::Datelike;
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").map(|d| d.weekday().num_days_from_monday()).unwrap_or(0)
}

fn build(town: &str, fc: Forecast) -> Weather {
    let c = &fc.current;
    let mut w = Weather {
        town: town.to_string(),
        temp: c.temperature_2m.round() as i32,
        sky: sky_of(c.weather_code),
        is_day: c.is_day != 0,
        code: c.weather_code,
        feels: c.apparent_temperature.round() as i32,
        humidity: c.relative_humidity_2m.round() as i32,
        dew: c.dew_point_2m.round() as i32,
        wind: c.wind_speed_10m.round() as i32,
        wind_dir: c.wind_direction_10m.round() as i32,
        gusts: c.wind_gusts_10m.round() as i32,
        pressure: c.pressure_msl.round() as i32,
        cloud: c.cloud_cover.round() as i32,
        visibility: (c.visibility / 1000.0) as f32,
        uv: c.uv_index as f32,
        ..Default::default()
    };
    if let Some(h) = &fc.hourly {
        // every other hour, from now, six of them
        w.hours = (0..h.time.len().min(h.temperature_2m.len()).min(h.weather_code.len()))
            .step_by(2)
            .take(6)
            .map(|i| (hour_of(&h.time[i]), h.temperature_2m[i].round() as i32, sky_of(h.weather_code[i]), h.is_day.get(i).copied().unwrap_or(1) != 0))
            .collect();
    }
    if let Some(d) = &fc.daily {
        let n = d.time.len().min(d.weather_code.len()).min(d.temperature_2m_max.len()).min(d.temperature_2m_min.len());
        w.days = (0..n)
            .map(|i| {
                let p = d.precipitation_probability_max.get(i).copied().flatten().unwrap_or(0.0);
                (weekday_of(&d.time[i]), d.temperature_2m_min[i].round() as i32, d.temperature_2m_max[i].round() as i32, sky_of(d.weather_code[i]), p.round() as i32)
            })
            .collect();
        w.rain_chance = w.days.first().map(|x| x.4).unwrap_or(0);
        w.rain_today = d.precipitation_sum.first().copied().flatten().unwrap_or(0.0) as f32;
        let hm = |t: Option<&String>| t.and_then(|t| t.split('T').nth(1)).unwrap_or("").to_string();
        w.sunrise = hm(d.sunrise.first());
        w.sunset = hm(d.sunset.first());
    }
    w
}

fn worker(st: Arc<Mutex<State>>) {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let mut place: Option<(String, Place)> = None;
    let mut next = Instant::now();
    let mut asked = (String::new(), false);
    let mut guessed: Option<String> = None;
    let mut guess_next = Instant::now();
    // failures wait 2, 4, 8, 16, then 30 minutes (never hammer the service)
    let mut fails: u32 = 0;
    let backoff = |n: &mut u32| {
        *n += 1;
        Instant::now() + Duration::from_secs((120u64 << (*n - 1).min(4)).min(30 * 60))
    };
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let (town, f) = {
            let s = st.lock().unwrap();
            (s.town.trim().to_string(), s.fahrenheit)
        };
        // "off" hides the weather; empty finds the town from the internet
        // address (GeoJS, once per run)
        if town.eq_ignore_ascii_case("off") {
            st.lock().unwrap().current = None;
            continue;
        }
        let town = if town.is_empty() {
            if guessed.is_none() && Instant::now() >= guess_next {
                match get("https://get.geojs.io/v1/ip/geo.json").map(|s| serde_json::from_str::<IpGeo>(&s)) {
                    Ok(Ok(g)) => match (g.city, g.latitude.parse::<f64>(), g.longitude.parse::<f64>()) {
                        (Some(c), Ok(la), Ok(lo)) if !c.is_empty() => {
                            tracing::info!("weather: town found from the internet address");
                            place = Some((format!("@{c}"), Place { name: c.clone(), latitude: la, longitude: lo }));
                            guessed = Some(format!("@{c}"));
                        }
                        _ => guess_next = Instant::now() + Duration::from_secs(600),
                    },
                    _ => {
                        tracing::warn!("weather: could not find the town from the internet address");
                        guess_next = Instant::now() + Duration::from_secs(120);
                    }
                }
            }
            match &guessed {
                Some(g) => g.clone(),
                None => continue,
            }
        } else {
            town
        };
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
                    next = backoff(&mut fails);
                    continue;
                }
                Err(e) => {
                    tracing::warn!("weather: geocoding failed: {e}");
                    next = backoff(&mut fails);
                    continue;
                }
            }
        }
        let Some((_, p)) = &place else { continue };
        let unit = if f { "&temperature_unit=fahrenheit" } else { "" };
        let url = format!(
            "https://api.open-meteo.com/v1/forecast?latitude={:.3}&longitude={:.3}\
             &current=temperature_2m,weather_code,is_day,apparent_temperature,relative_humidity_2m,dew_point_2m,wind_speed_10m,wind_direction_10m,wind_gusts_10m,pressure_msl,cloud_cover,visibility,uv_index\
             &hourly=temperature_2m,weather_code,is_day&forecast_hours=12\
             &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,precipitation_sum,sunrise,sunset\
             &forecast_days=7&timezone=auto{unit}",
            p.latitude, p.longitude
        );
        match get(&url).map(|s| serde_json::from_str::<Forecast>(&s)) {
            Ok(Ok(fc)) => {
                let w = build(&p.name, fc);
                tracing::info!("weather: {} {}° {}", w.town, w.temp, words_of(w.code));
                st.lock().unwrap().current = Some(w);
                fails = 0;
            }
            Ok(Err(e)) => {
                tracing::warn!("weather: bad forecast reply: {e}");
                next = backoff(&mut fails);
            }
            Err(e) => {
                tracing::warn!("weather: forecast failed: {e}");
                next = backoff(&mut fails);
            }
        }
    }
}

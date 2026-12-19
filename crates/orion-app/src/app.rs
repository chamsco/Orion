use orion_core::config::{self, parse_hex_color, Config};
use orion_core::ical;
use orion_core::layout::{overlay_height, HitRect as Hit, RegionPlanner, RESERVE_H};
use orion_core::theme::{hsl, rgb_to_hsl, Rgba, Theme};
use orion_platform::win::apps::{self, IconImage, OpenApp};
use orion_platform::win::launcher::{self, LaunchItem};
use orion_platform::win::qs::{self, QsCommand, QsHandle};
use orion_platform::win::stash::{self, StashHandle};
use orion_platform::win::winkey;
use orion_platform::win::thumbs::Thumbs;
use orion_platform::win::audio::{self, Meter};
use orion_platform::win::media::{self, MediaCommand, MediaHandle};
use orion_platform::win::monitors::{self, Monitor};
use orion_platform::win::notify::{self, Notif};
use orion_platform::win::overlay;
use orion_platform::win::shell::{self, AppBar};
use orion_platform::win::weather::{self, Sky};
use orion_platform::win::{calendar, keys, lyrics, mediakeys, perf, procmem, tray, update};
use orion_platform::win::{game, glass, helper, power, sysinfo, taskbar, user, wallpaper, RawHwnd};
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::WinitWindowAccessor;
use slint::{Color, ComponentHandle, Image, Model, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

slint::include_modules!();

mod chat;
mod prompter;
mod settings;

const WALLPAPER_EVERY: Duration = Duration::from_secs(60);
/// How long a notification stays in the pill.
fn alert_for(cfg: &Config) -> Duration {
    Duration::from_secs(cfg.panel.alert_seconds.clamp(2, 30) as u64)
}
const MENU_W: f32 = 252.0;

struct Entry {
    exe: String,
    /// Its open windows, in Z order.
    hwnds: Vec<RawHwnd>,
    pinned: bool,
    /// Shortcut to open it with (Windows taskbar pins); else the exe is run.
    target: Option<String>,
}

// Window peek card geometry; must match bar.slint.
const CARD_W: f32 = 196.0;
const CARD_TITLE: f32 = 30.0;
const THUMB_H: f32 = 116.0;
const CARD_GAP: f32 = 10.0;
const WINS_PAD: f32 = 10.0;

struct Bar {
    ui: BarWindow,
    mon: Monitor,
    hwnd: Option<RawHwnd>,
    appbar: Option<AppBar>,
    planner: RegionPlanner,
    scale: f32,
    /// Physical rectangle the overlay must occupy.
    rect: (i32, i32, i32, i32),
    raised: bool,
    /// Last targets reported by the UI (logical px), for outside-click tests.
    hits: Vec<Hit>,
    /// Windows shown in the window peek, and their live previews.
    peek: Vec<(RawHwnd, bool)>,
    /// Alt+Tab: the windows shown, in order.
    switch: Vec<RawHwnd>,
    switch_at: Option<Instant>,
    thumbs: Thumbs,
    /// The overlay currently takes the keyboard (Start, the to-do box);
    /// it has had focus since; the window to give focus back to.
    kb_on: bool,
    start_focused: bool,
    /// Auto-hide: the bar is slid away; since when the pointer has been off it.
    /// The bar sits at the bottom edge (flipped layer, mirrored geometry).
    docked: bool,
    hidden: bool,
    away_since: Option<Instant>,
    /// How far the bar has slid away (0 in view, 1 gone) and the slide in
    /// progress (start, from, to); the frosted strip follows it.
    hide_k: f32,
    hide_anim: Option<(Instant, f32, f32)>,
    prev_fg: Option<RawHwnd>,
    /// A window shown in front while its card in the window peek is hovered.
    looking: Option<apps::Shown>,
    /// Frosted glass: the strip behind the bar, and what the blur under the
    /// islands was last set to (on, tint).
    strip: Option<glass::Strip>,
    /// The blur under the islands and panels: its own window, cut to the
    /// same shapes as the bar (blurring the bar's own window blurred most
    /// of the screen in v12).
    pane: Option<glass::Strip>,
    glass_set: Option<(bool, u32)>,
}

/// Start's lists, filled by a worker thread (shell calls are slow).
#[derive(Default)]
struct Launch {
    rev: u64,
    all: Vec<LaunchItem>,
    pins: Vec<LaunchItem>,
    recent: Vec<LaunchItem>,
}

/// Everything shown in the islands except apps. Compared each tick so the
/// UI is only touched when something actually changed (no needless repaints).
#[derive(Clone, PartialEq, Default)]
struct Texts {
    time: String,
    date_short: String,
    date_long: String,
    greeting: String,
    battery: String,
    battery_frac: f32,
    battery_sub: String,
    saver: bool,
    charging: bool,
    mem_visible: bool,
    mem_pct: String,
    mem_used: String,
    mem_frac: f32,
    mem_total: String,
    has_media: bool,
    title: String,
    artist: String,
    elapsed: String,
    lyric_a: String,
    lyric_b: String,
    lyric_c: String,
    playing: bool,
    progress: f32,
    has_weather: bool,
    weather_temp: String,
    weather_sky: i32,
    weather_day: bool,
    timer_active: bool,
    timer_text: String,
    timer_frac: f32,
    focus_active: bool,
    focus_until: String,
    pill_time: String,
    focus_frac: f32,
    notif_denied: bool,
    notif_peek: bool,
    peek_kind: i32,
    peek_title: String,
    peek_body: String,
    user_name: String,
    user_initial: String,
    dnd: bool,
    quiet: bool,
    volume: f32,
    muted: bool,
    mic_present: bool,
    mic_muted: bool,
    wifi_present: bool,
    wifi_on: bool,
    wifi_sub: String,
    wifi_bars: i32,
    bt_present: bool,
    bt_on: bool,
    start_armed: String,
    timer_done: bool,
}

/// A short pop-up in the pill: a new notification, or the timer ending.
struct Alert {
    kind: i32,
    title: String,
    body: String,
    image: Option<Image>,
    until: Instant,
}

struct Countdown {
    start: Instant,
    total: Duration,
}

impl Countdown {
    fn left(&self, now: Instant) -> Duration {
        self.total.saturating_sub(now.duration_since(self.start))
    }
    fn frac(&self, now: Instant) -> f32 {
        (now.duration_since(self.start).as_secs_f32() / self.total.as_secs_f32().max(1.0)).clamp(0.0, 1.0)
    }
}

struct App {
    cfg: Config,
    cfg_mtime: Option<SystemTime>,
    bars: Vec<Bar>,
    entries: Vec<Entry>,
    apps_key: Vec<(String, usize, bool)>,
    apps_model: Vec<AppItem>,
    icons: HashMap<String, Option<Image>>,
    /// Program names by exe (lowercase), for the switcher.
    exe_names: HashMap<String, String>,
    media: MediaHandle,
    media_rev: u64,
    lyrics: lyrics::Handle,
    lyrics_asked: (String, String),
    media_pos: (u64, Instant),
    /// The lyric line being sung: (start ms, end ms, playing), for the
    /// left-to-right light-up drawn every frame.
    lyric_span: Option<(u64, u64, bool)>,
    artwork: Option<Image>,
    /// the artwork shrunk to a few pixels: drawn large it is a soft blur
    artwork_soft: Option<Image>,
    glow: Rgba,
    texts: Texts,
    game: bool,
    game_ticks: u8,
    theme: Theme,
    wp_key: String,
    /// The wallpaper's main colour, once read.
    wp_rgb: Option<(u8, u8, u8)>,
    /// Light islands right now (the setting, or Windows' app mode on "auto").
    light: bool,
    theme_built: bool,
    /// Blur state last applied to the settings and chat windows.
    glass_win: (Option<(bool, u32)>, Option<(bool, u32)>),
    /// Last attempt to start the admin helper's task.
    helper_try: Option<Instant>,
    /// Size factor last applied, and whether the settings / chat window
    /// got it.
    size_applied: f32,
    size_win: (bool, bool),
    /// Plan usage widget: what was last shown (to touch the UI only on change).
    usage_key: Option<(bool, bool, i64, i64)>,
    wp_next: Instant,
    wp_result: Arc<Mutex<Option<((u8, u8, u8), String)>>>,
    meter: Meter,
    sound_until: Instant,
    sound_live: bool,
    sound_level: f32,
    notes: Arc<Mutex<notify::Snapshot>>,
    seen: HashSet<u32>,
    notes_primed: bool,
    notes_key: Vec<(u32, String)>,
    logos: HashMap<String, Image>,
    alert: Option<Alert>,
    weather: Arc<Mutex<weather::State>>,
    name: Arc<Mutex<Option<String>>>,
    timer: Option<Countdown>,
    focus: Option<Countdown>,
    /// Do not disturb or a focus session was on last frame.
    quiet_was: bool,
    passthrough_until: Option<Instant>,
    mouse_was_down: bool,
    menu_target: (String, i32),
    qs: QsHandle,
    /// The speaker level, read fast so the volume keys show in the pill.
    vol_now: Arc<Mutex<qs::VolumeNow>>,
    vol_rev: u64,
    outs_seen: Vec<qs::OutDev>,
    bright_override: Option<(f32, Instant)>,
    qs_was_open: bool,
    /// Volume set by a drag, shown until the device reports it.
    vol_override: Option<(f32, Instant)>,
    launch: Arc<Mutex<Launch>>,
    launch_rev: u64,
    launch_tx: std::sync::mpsc::Sender<()>,
    /// Targets behind Start's lists, in the order shown.
    start_pins: Vec<String>,
    start_all: Vec<(String, String)>,
    start_recent: Vec<(String, String)>,
    start_results: Vec<String>,
    settings: Option<SettingsWindow>,
    chat: chat::ChatState,
    prompter: prompter::PrompterState,
    procmem: procmem::Handle,
    procmem_rev: u64,
    calendar: calendar::Handle,
    tray_rev: u64,
    upd: Arc<Mutex<UpdState>>,
    upd_tx: std::sync::mpsc::Sender<()>,
    upd_auto: Arc<std::sync::atomic::AtomicBool>,
    upd_seen: UpdState,
    wx_shown: Option<weather::Weather>,
    stash_seen: u64,
    stash_primed: bool,
    my_events: Vec<MyEvent>,
    /// Calendar heads-ups already shown: (event, start, 1 soon / 2 now).
    heads_done: HashSet<(String, chrono::NaiveDateTime, u8)>,
    my_rev: u64,
    wp_lib: Arc<Mutex<WpLib>>,
    wp_lib_rev: u64,
    wp_paths: Vec<std::path::PathBuf>,
    wp_added: Arc<Mutex<Option<String>>>,
    /// How often and how lately each app was in front; kept between runs.
    usage: orion_core::appsrank::Usage,
    usage_dirty: bool,
    usage_saved: Instant,
    /// The apps that did not fit on the island, best first (behind the "…").
    overflow: Vec<(Entry, String, Option<Image>)>,
    /// An app started from the apps island, until its first window shows.
    launching: Option<(String, Instant)>,
    tray_icons: Vec<tray::TrayIcon>,
    tray_imgs: HashMap<(isize, u32, u64), Image>,
    cal_rev: u64,
    agenda_key: (u64, i64),
    start_icons: HashMap<String, Image>,
    armed: Option<(String, Instant)>,
    /// Windows taskbar pins: (exe, name, shortcut, icon).
    taskbar_pins: Vec<(String, String, String, Option<Image>)>,
    stash: StashHandle,
    stash_rev: u64,
    stash_ids: Vec<(u64, stash::Kind, String)>,
    stash_imgs: HashMap<u64, Image>,
    todos: Vec<Todo>,
    todos_dirty: bool,
    /// Notifications shown in the panel, and those dismissed from it.
    notes_shown: Vec<Notif>,
    dismissed: HashSet<u32>,
    cal_offset: i32,
    cal_key: (i32, u32, u32, i32),
    cal_sunday: bool,
    picture: Arc<Mutex<Option<(u32, u32, Vec<u8>)>>>,
    picture_shown: bool,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Todo {
    text: String,
    done: bool,
}

fn todo_path() -> std::path::PathBuf {
    orion_platform::state::data_dir().join("todo.json")
}

/// An event typed into the calendar ("Dentist Friday 3pm").
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct MyEvent {
    id: i32,
    title: String,
    start: chrono::NaiveDateTime,
    end: chrono::NaiveDateTime,
    all_day: bool,
}

fn events_path() -> std::path::PathBuf {
    orion_platform::state::data_dir().join("events.json")
}

fn load_events() -> Vec<MyEvent> {
    std::fs::read(events_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_events(e: &[MyEvent]) {
    let p = events_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(b) = serde_json::to_vec_pretty(e) {
        let _ = std::fs::write(p, b);
    }
}

fn load_todos() -> Vec<Todo> {
    std::fs::read(todo_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_todos(t: &[Todo]) {
    let p = todo_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(b) = serde_json::to_vec_pretty(t) {
        let _ = std::fs::write(p, b);
    }
}

type Shared = Rc<RefCell<App>>;

/// The same colour, not see-through (windows without the blur behind).
fn opaque(c: Rgba) -> Rgba {
    (c.0, c.1, c.2, 255)
}

fn color(c: Rgba) -> Color {
    Color::from_argb_u8(c.3, c.0, c.1, c.2)
}

/// Bring the app that plays the music forward (its window when one is open,
/// else start it from its AppUserModelID).
fn open_media_source(app: &mut App, src: &str) {
    if src.is_empty() {
        return;
    }
    let lower = src.to_lowercase();
    // `Package_hash!App` -> "app" and "package"; `Spotify.exe` -> "spotify"
    let mut keys: Vec<String> = Vec::new();
    if let Some((pkg, id)) = lower.split_once('!') {
        keys.push(id.trim_end_matches(".exe").to_string());
        keys.push(pkg.split('_').next().unwrap_or(pkg).rsplit('.').next().unwrap_or(pkg).to_string());
    } else {
        keys.push(lower.trim_end_matches(".exe").to_string());
    }
    keys.retain(|k| k.len() >= 3);
    for w in apps::list_windows() {
        let stem = std::path::Path::new(&w.exe)
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !stem.is_empty() && keys.iter().any(|k| *k == stem || k.contains(&stem) || stem.contains(k.as_str())) {
            for b in &app.bars {
                b.ui.set_pill_open(false);
            }
            apps::activate(w.hwnd);
            return;
        }
    }
    user::open(&format!("shell:AppsFolder\\{src}"), None);
}

/// A very soft blur of the artwork with no blur filter: average it down to
/// 5x5, then spread that smoothly over 40x40 (scaled up again on screen it
/// reads as frosted colour, with no blocks).
fn soften(w: u32, h: u32, rgba: &[u8]) -> Image {
    const N: u32 = 5;
    const M: u32 = 40;
    let mut grid = [[0f32; 3]; (N * N) as usize];
    if w > 0 && h > 0 && rgba.len() >= (w * h * 4) as usize {
        for gy in 0..N {
            for gx in 0..N {
                let (x0, x1) = (gx * w / N, ((gx + 1) * w / N).max(gx * w / N + 1));
                let (y0, y1) = (gy * h / N, ((gy + 1) * h / N).max(gy * h / N + 1));
                let mut acc = [0f64; 3];
                let mut n = 0f64;
                for y in (y0..y1.min(h)).step_by(2) {
                    for x in (x0..x1.min(w)).step_by(2) {
                        let i = ((y * w + x) * 4) as usize;
                        for c in 0..3 {
                            acc[c] += rgba[i + c] as f64;
                        }
                        n += 1.0;
                    }
                }
                for c in 0..3 {
                    grid[(gy * N + gx) as usize][c] = (acc[c] / n.max(1.0)) as f32;
                }
            }
        }
    }
    // smoothstep between cell centres
    let at = |gx: usize, gy: usize| grid[gy.min(N as usize - 1) * N as usize + gx.min(N as usize - 1)];
    let mut out = vec![0u8; (M * M * 4) as usize];
    for y in 0..M {
        for x in 0..M {
            let fx = ((x as f32 + 0.5) / M as f32 * N as f32 - 0.5).max(0.0);
            let fy = ((y as f32 + 0.5) / M as f32 * N as f32 - 0.5).max(0.0);
            let (ix, iy) = (fx.floor() as usize, fy.floor() as usize);
            let (tx, ty) = (fx - ix as f32, fy - iy as f32);
            let (tx, ty) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
            let o = ((y * M + x) * 4) as usize;
            for c in 0..3 {
                let top = at(ix, iy)[c] * (1.0 - tx) + at(ix + 1, iy)[c] * tx;
                let bot = at(ix, iy + 1)[c] * (1.0 - tx) + at(ix + 1, iy + 1)[c] * tx;
                out[o + c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
            }
            out[o + 3] = 255;
        }
    }
    rgba_image(M, M, &out)
}

fn rgba_image(w: u32, h: u32, rgba: &[u8]) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba, w, h))
}

/// Set when the user asked to restart into a downloaded update.
static RESTARTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the updater thread knows, for the bar and the settings.
#[derive(Default, Clone, PartialEq)]
struct UpdState {
    status: String,
    ready: Option<String>,
    busy: bool,
}

/// Checks GitHub at start-up (after 20 s) and every 6 hours while automatic
/// updates are on; a message on the channel checks at once.
fn spawn_updater(auto: Arc<std::sync::atomic::AtomicBool>) -> (Arc<Mutex<UpdState>>, std::sync::mpsc::Sender<()>) {
    use std::sync::atomic::Ordering;
    const ME: &str = env!("CARGO_PKG_VERSION");
    let ready = update::pending().filter(|v| update::newer(v, ME));
    let st = Arc::new(Mutex::new(UpdState {
        status: if let Some(v) = &ready { format!("Orion {v} is ready") } else { String::new() },
        ready,
        busy: false,
    }));
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let s = st.clone();
    let _ = std::thread::Builder::new().name("orion-update".into()).spawn(move || {
        let mut wait = Duration::from_secs(20);
        loop {
            let manual = match rx.recv_timeout(wait) {
                Ok(()) => true,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => false,
                Err(_) => return,
            };
            wait = Duration::from_secs(6 * 3600);
            if !manual && !auto.load(Ordering::SeqCst) {
                continue;
            }
            if s.lock().unwrap().ready.is_some() {
                continue;
            }
            let set = |t: String, busy: bool| {
                let mut g = s.lock().unwrap();
                g.status = t;
                g.busy = busy;
            };
            set("Checking…".into(), true);
            // a short beat so a manual check reads as one
            std::thread::sleep(Duration::from_millis(700));
            match update::latest() {
                update::Latest::Unreachable => set("No connection to the update server. Trying again later.".into(), false),
                update::Latest::None => set(format!("You have the latest version ({ME})"), false),
                update::Latest::Found(r) if update::newer(&r.version, ME) => {
                    set(format!("Downloading Orion {}…", r.version), true);
                    if update::download(&r) {
                        let mut g = s.lock().unwrap();
                        g.status = format!("Orion {} is ready", r.version);
                        g.ready = Some(r.version.clone());
                        g.busy = false;
                        tracing::info!("update {} downloaded", r.version);
                    } else {
                        set("The download failed; trying again later".into(), false);
                    }
                }
                update::Latest::Found(_) => set(format!("You have the latest version ({ME})"), false),
            }
        }
    });
    (st, tx)
}

/// Install the downloaded update and restart into it.
fn restart_into_update(app: &mut App) {
    if update::install() {
        RESTARTING.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = slint::quit_event_loop();
    } else {
        app.alert = Some(Alert { kind: 1, title: "The update could not be installed".into(), body: "Orion keeps running as it is.".into(), image: None, until: Instant::now() + alert_for(&app.cfg) });
    }
}

pub fn run() {
    let _log_guard = init_logging();
    update::cleanup();
    if std::env::args().any(|a| a == "--restore") {
        taskbar::restore();
        return;
    }
    // Started directly (not by the guard)? Hand over to the guard so the
    // taskbar always comes back, whatever happens to us.
    if std::env::var_os("ORION_GUARDED").is_none() {
        if let Ok(me) = std::env::current_exe() {
            let guard = me.with_file_name("orion-guard.exe");
            if guard.exists() && std::process::Command::new(&guard).spawn().is_ok() {
                tracing::info!("handed over to the guard");
                return;
            }
        }
    }
    if !orion_platform::win::single_instance("Local\\OrionShell") {
        tracing::info!("already running");
        return;
    }
    std::panic::set_hook(Box::new(|info| {
        tracing::error!("panic: {info}");
        taskbar::restore();
    }));
    orion_platform::win::init_dpi_awareness();

    if taskbar::needs_recovery() {
        tracing::warn!("previous run left the taskbar hidden; restoring first");
        taskbar::restore();
    }

    let path = config::config_path();
    let cfg = Config::load_or_default(&path);
    {
        // the calendar links are secret: never in the log
        let mut shown = cfg.clone();
        shown.calendar.links = shown.calendar.links.iter().map(|_| "<hidden>".to_string()).collect();
        tracing::info!("config: {shown:?}");
    }

    let (r, g, b) = parse_hex_color(&cfg.appearance.accent).unwrap_or((0x8a, 0xb4, 0xff));
    let hide = cfg.shell.hide_taskbar;
    let weather = weather::spawn(&cfg.weather.town, cfg.weather.units == "fahrenheit");
    let name = Arc::new(Mutex::new(None));
    {
        let n = name.clone();
        let fixed = cfg.appearance.name.trim().to_string();
        std::thread::spawn(move || {
            let v = if fixed.is_empty() { user::first_name() } else { fixed };
            tracing::info!("greeting name: {v:?}");
            *n.lock().unwrap() = Some(v);
        });
    }
    let (launch, launch_tx) = spawn_launcher();
    let picture = Arc::new(Mutex::new(None));
    {
        let p = picture.clone();
        std::thread::spawn(move || {
            let pic = user::account_picture(96);
            tracing::info!("account picture: {}", if pic.is_some() { "found" } else { "none" });
            *p.lock().unwrap() = pic;
        });
    }
    let cal_handle = calendar::spawn(&cfg.calendar.links);
    let upd_auto = Arc::new(std::sync::atomic::AtomicBool::new(cfg.shell.auto_update));
    let (upd_state, upd_tx) = spawn_updater(upd_auto.clone());
    let app: Shared = Rc::new(RefCell::new(App {
        cfg_mtime: mtime(&path),
        cfg,
        bars: Vec::new(),
        entries: Vec::new(),
        apps_key: Vec::new(),
        apps_model: Vec::new(),
        icons: HashMap::new(),
        exe_names: HashMap::new(),
        media: media::spawn(),
        media_rev: u64::MAX,
        lyrics: lyrics::spawn(),
        lyrics_asked: Default::default(),
        media_pos: (0, Instant::now()),
        lyric_span: None,
        artwork: None,
        artwork_soft: None,
        glow: (0x5f, 0x2d, 0x31, 255),
        texts: Texts::default(),
        game: false,
        game_ticks: 0,
        theme: Theme::from_accent(r, g, b),
        wp_key: String::new(),
        wp_rgb: None,
        light: false,
        theme_built: false,
        glass_win: (None, None),
        helper_try: None,
        size_applied: 1.0,
        size_win: (false, false),
        usage_key: None,
        wp_next: Instant::now(),
        wp_result: Arc::new(Mutex::new(None)),
        meter: audio::spawn(),
        sound_until: Instant::now(),
        sound_live: false,
        sound_level: 0.0,
        notes: notify::spawn(),
        seen: HashSet::new(),
        notes_primed: false,
        notes_key: Vec::new(),
        logos: HashMap::new(),
        alert: None,
        weather,
        name,
        timer: None,
        focus: None,
        quiet_was: false,
        passthrough_until: None,
        mouse_was_down: false,
        menu_target: (String::new(), -1),
        qs: qs::spawn(),
        vol_now: qs::watch_volume(),
        vol_rev: 0,
        outs_seen: Vec::new(),
        bright_override: None,
        qs_was_open: false,
        vol_override: None,
        launch,
        launch_rev: 0,
        launch_tx,
        start_pins: Vec::new(),
        start_all: Vec::new(),
        start_recent: Vec::new(),
        start_results: Vec::new(),
        settings: None,
        chat: Default::default(),
        prompter: Default::default(),
        procmem: procmem::spawn(),
        procmem_rev: 0,
        calendar: cal_handle,
        tray_rev: u64::MAX,
        upd: upd_state,
        upd_tx,
        upd_auto,
        upd_seen: UpdState::default(),
        wx_shown: None,
        stash_seen: 0,
        stash_primed: false,
        my_events: load_events(),
        heads_done: HashSet::new(),
        my_rev: 0,
        wp_lib: Arc::default(),
        wp_lib_rev: 0,
        wp_paths: Vec::new(),
        wp_added: Arc::default(),
        usage: orion_core::appsrank::Usage::load(&usage_path()),
        usage_dirty: false,
        usage_saved: Instant::now(),
        overflow: Vec::new(),
        launching: None,
        tray_icons: Vec::new(),
        tray_imgs: HashMap::new(),
        cal_rev: 0,
        agenda_key: (u64::MAX, 0),
        start_icons: HashMap::new(),
        armed: None,
        taskbar_pins: Vec::new(),
        stash: stash::spawn(orion_platform::state::data_dir().join("stash")),
        stash_rev: u64::MAX,
        stash_ids: Vec::new(),
        stash_imgs: HashMap::new(),
        todos: load_todos(),
        todos_dirty: true,
        notes_shown: Vec::new(),
        dismissed: HashSet::new(),
        cal_offset: 0,
        cal_key: (0, 0, 0, i32::MIN),
        cal_sunday: false,
        picture,
        picture_shown: false,
    }));
    settings::init(&app);
    chat::init(&app);
    prompter::init(&app);
    load_wallpapers(&app.borrow(), false);

    sync_monitors(&app);
    notify::request_access();
    if hide {
        taskbar::hide();
    }

    // Timers must stay alive for the whole run.
    let region = Timer::default();
    let a = app.clone();
    region.start(TimerMode::Repeated, Duration::from_millis(33), move || tick_region(&a));
    let fast = Timer::default();
    let a = app.clone();
    fast.start(TimerMode::Repeated, Duration::from_millis(250), move || tick_texts(&a));
    let slow = Timer::default();
    let a = app.clone();
    slow.start(TimerMode::Repeated, Duration::from_secs(1), move || tick_slow(&a));

    if let Err(e) = slint::run_event_loop_until_quit() {
        tracing::error!("event loop failed: {e}");
    }

    // Clean shutdown: give the desktop back before exiting.
    tray::stop();
    {
        let mut a = app.borrow_mut();
        for b in &mut a.bars {
            if let Some(ab) = b.appbar.as_mut() {
                ab.release();
            }
        }
    }
    winkey::uninstall();
    taskbar::restore();
    tracing::info!("clean exit");
    if RESTARTING.load(std::sync::atomic::Ordering::SeqCst) {
        if std::env::var_os("ORION_GUARDED").is_some() {
            std::process::exit(update::RESTART_CODE);
        }
        if let Ok(me) = std::env::current_exe() {
            let _ = std::process::Command::new(me).spawn();
        }
    }
}

fn init_logging() -> tracing_appender::non_blocking::WorkerGuard {
    let dir = orion_platform::state::log_dir();
    let (w, guard) = tracing_appender::non_blocking(tracing_appender::rolling::daily(dir, "orion.log"));
    let _ = tracing_subscriber::fmt().with_writer(w).with_ansi(false).try_init();
    guard
}

fn mtime(p: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn save_config(app: &mut App) {
    let path = config::config_path();
    if let Err(e) = app.cfg.save(&path) {
        tracing::warn!("cannot save config: {e}");
    }
    app.cfg_mtime = mtime(&path);
}

fn hwnd_of(ui: &BarWindow) -> Option<RawHwnd> {
    window_hwnd(ui.window())
}

fn window_hwnd(w: &slint::Window) -> Option<RawHwnd> {
    w.with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        })
        .flatten()
}

fn apply_theme(ui: &BarWindow, t: &Theme) {
    ui.set_island_top(color(t.island_top));
    ui.set_island_bottom(color(t.island_bottom));
    ui.set_accent(color(t.accent));
    ui.set_accent_soft(color(t.accent_soft));
    ui.set_text_c(color(t.text));
    ui.set_muted_c(color(t.muted));
    ui.set_panel_mid(color(t.panel_mid));
    ui.set_panel_bottom(color(t.panel_bottom));
    ui.set_card_c(color(t.card));
    ui.set_tile_on(color(t.tile_on));
    ui.set_tile_light(color(t.tile_light));
    ui.set_on_tile(color(t.on_tile));
}

fn apply_config_to_ui(ui: &BarWindow, cfg: &Config) {
    ui.global::<Dock>().set_flip(cfg.shell.dock_bottom);
    ui.set_liquid(cfg.appearance.liquid);
    ui.set_lyrics_follow(cfg.panel.lyrics_follow);
    ui.set_timer_presets(slint::ModelRc::new(slint::VecModel::from(
        cfg.panel.timer_presets.iter().map(|&m| m as i32).collect::<Vec<_>>(),
    )));
    ui.set_focus_presets(slint::ModelRc::new(slint::VecModel::from(
        cfg.panel.focus_presets.iter().map(|&m| m as i32).collect::<Vec<_>>(),
    )));
    ui.set_home_tiles(cfg.panel.layout == "tiles");
    ui.set_show_media(cfg.panel.show_media);
    ui.set_show_stash(cfg.panel.show_stash);
    ui.set_show_todo(cfg.panel.show_todo);
    ui.set_show_notifs(cfg.panel.show_notifs);
    ui.set_show_cal(cfg.panel.show_calendar);
    ui.set_peek_on_hover(cfg.shell.peek_on_hover);
    ui.set_wp_visible(cfg.appearance.show_wallpaper);
    ui.set_gap(match cfg.appearance.spacing.as_str() { "tight" => 6.0, "roomy" => 16.0, _ => 10.0 });
    ui.set_peek_k(match cfg.appearance.peek_speed.as_str() { "quick" => 0.55, "relaxed" => 1.7, _ => 1.0 });
    ui.set_boot_anim(cfg.appearance.startup_animation);
    ui.set_magnify(cfg.appearance.magnify);
}

/// Run `f` with the app state, unless it is busy (re-entrant UI callback).
fn with_app(w: &Weak<RefCell<App>>, f: impl FnOnce(&mut App)) {
    if let Some(rc) = w.upgrade() {
        if let Ok(mut app) = rc.try_borrow_mut() {
            f(&mut app);
        }
    }
}

fn make_bar(shared: &Shared, mon: Monitor, idx: usize) -> Bar {
    let ui = BarWindow::new().expect("create window");

    // liquid joins, rendered as pictures (orion-core liquid.rs)
    {
        let win = ui.as_weak();
        ui.on_join_image(move |w, h, ae, at, ah, bs, bt, bh, ih, pres, reach, fade, col, shade| {
            let scale = win.upgrade().map(|u| u.window().scale_factor()).unwrap_or(1.0);
            let c = |c: slint::Color| [c.red(), c.green(), c.blue(), c.alpha()];
            let j = orion_core::liquid::Join {
                w, h, a_end: ae, a_top: at, a_h: ah, b_start: bs, b_top: bt, b_h: bh, ih, pres, reach, scale, fade,
                color: c(col), shade: c(shade),
            };
            match orion_core::liquid::render(&j) {
                Some((pw, ph, px)) => {
                    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(pw, ph);
                    buf.make_mut_bytes().copy_from_slice(&px);
                    slint::Image::from_rgba8_premultiplied(buf)
                }
                None => slint::Image::default(),
            }
        });
    }
    let weak: Weak<RefCell<App>> = Rc::downgrade(shared);

    {
        let w = weak.clone();
        ui.on_app_clicked(move |i| {
            with_app(&w, |app| {
                let Some(e) = app.entries.get(i as usize) else { return };
                match e.hwnds.first() {
                    // the taskbar's behaviour: clicking the app in front minimises it
                    Some(&h) if apps::is_foreground(h) => apps::minimize(h),
                    Some(&h) => apps::activate(h),
                    None => {
                        open_entry(e);
                        app.launching = Some((e.exe.clone(), Instant::now()));
                        show_launching(app);
                    }
                }
            })
        });
    }
    {
        let w = weak.clone();
        let me = ui.as_weak();
        ui.on_wins_request(move |i| {
            let Some(ui) = me.upgrade() else { return };
            with_app(&w, |app| fill_peek(app, idx, &ui, i as usize));
        });
        let w = weak.clone();
        ui.on_win_activate(move |k| {
            with_app(&w, |app| {
                let Some(bar) = app.bars.get_mut(idx) else { return };
                let Some(&(h, _)) = bar.peek.get(k as usize) else { return };
                // The window being looked at stays where it is.
                if let Some(s) = bar.looking.take() {
                    if s.hwnd() == h {
                        apps::keep(s);
                    } else {
                        apps::put_back(s);
                    }
                }
                apps::activate(h);
            })
        });
        let w = weak.clone();
        ui.on_win_look(move |k| {
            with_app(&w, |app| {
                let Some(bar) = app.bars.get_mut(idx) else { return };
                if let Some(s) = bar.looking.take() {
                    apps::put_back(s);
                }
                if k >= 0 {
                    if let Some(&(h, _)) = bar.peek.get(k as usize) {
                        bar.looking = Some(apps::show_for_look(h));
                    }
                }
            })
        });
        let w = weak.clone();
        let me = ui.as_weak();
        ui.on_win_close(move |k| {
            let Some(ui) = me.upgrade() else { return };
            with_app(&w, |app| {
                let Some(bar) = app.bars.get_mut(idx) else { return };
                if (k as usize) < bar.peek.len() {
                    let (h, _) = bar.peek.remove(k as usize);
                    user::close_window(h);
                }
                if bar.peek.is_empty() {
                    ui.invoke_hide_wins();
                }
                let i = ui.get_peek_app() as usize;
                set_peek_model(app, idx, &ui, i);
            })
        });
    }
    {
        let w = weak.clone();
        let me = ui.as_weak();
        ui.on_qs_action(move |a| {
            let Some(ui) = me.upgrade() else { return };
            with_app(&w, |app| qs_action(app, &ui, a.as_str()));
        });
        let w3 = weak.clone();
        ui.on_qs_set_brightness(move |v| {
            with_app(&w3, |app| {
                app.bright_override = Some((v.clamp(0.0, 1.0), Instant::now() + Duration::from_millis(1500)));
                app.qs.send(QsCommand::SetBrightness(v.clamp(0.0, 1.0)));
            })
        });
        let w2 = weak.clone();
        ui.on_qs_pick_output(move |i| {
            with_app(&w2, |app| {
                if i >= 0 {
                    app.qs.send(QsCommand::SetOutput(i as usize));
                }
            })
        });
        let w = weak.clone();
        ui.on_qs_set_volume(move |v| {
            with_app(&w, |app| {
                let v = v.clamp(0.0, 1.0);
                app.vol_override = Some((v, Instant::now() + Duration::from_millis(1800)));
                app.qs.send(QsCommand::SetVolume(v));
                for b in &app.bars {
                    b.ui.set_volume(v);
                }
            })
        });
    }
    {
        let w = weak.clone();
        let me = ui.as_weak();
        ui.on_start_opened(move || {
            let Some(ui) = me.upgrade() else { return };
            with_app(&w, |app| {
                let _ = app.launch_tx.send(()); // fresh Recent list
                if let Some(bar) = app.bars.get_mut(idx) {
                    keyboard(bar, true);
                }
                ui.invoke_focus_search();
                app.start_results.clear();
                ui.set_start_results(slint::ModelRc::default());
            });
        });
        let w = weak.clone();
        ui.on_start_closed(move || {
            with_app(&w, |app| {
                app.armed = None;
            });
        });
        let w = weak.clone();
        let me = ui.as_weak();
        ui.on_start_search(move |q| {
            let Some(ui) = me.upgrade() else { return };
            with_app(&w, |app| start_search(app, &ui, q.as_str()));
        });
        let w = weak.clone();
        ui.on_start_launch(move |kind, i| {
            with_app(&w, |app| {
                let i = i as usize;
                let target = match kind.as_str() {
                    "pinned" => app.start_pins.get(i).cloned(),
                    "results" => app.start_results.get(i).cloned(),
                    "recent" => app.start_recent.get(i).map(|r| r.1.clone()),
                    _ => app.start_all.get(i).map(|r| r.1.clone()),
                };
                if let Some(t) = target {
                    // The app opening takes the keyboard; do not hand it back.
                    for b in &mut app.bars {
                        b.prev_fg = None;
                    }
                    open_target(app, &t);
                }
            })
        });
        let w = weak.clone();
        let me = ui.as_weak();
        ui.on_switch_pick(move |k| {
            let Some(ui) = me.upgrade() else { return };
            ui.set_switch_sel(k);
            with_app(&w, |app| {
                if let Some(i) = app.bars.iter().position(|b| b.ui.get_switch_open()) {
                    switch_commit(app, i);
                }
            });
        });
        let w = weak.clone();
        ui.on_switch_close_win(move |k| {
            with_app(&w, |app| {
                if let Some(i) = app.bars.iter().position(|b| b.ui.get_switch_open()) {
                    switch_close_win(app, i, k);
                }
            });
        });
        let w = weak.clone();
        ui.on_start_action(move |i, k| with_app(&w, |app| start_action(app, i as usize, k as usize)));
        let w = weak.clone();
        let me = ui.as_weak();
        ui.on_start_power(move |p| {
            let Some(ui) = me.upgrade() else { return };
            with_app(&w, |app| start_power(app, &ui, p.as_str()));
        });
    }
    ui.on_start_clicked(apps::open_start);
    {
        let w = weak.clone();
        ui.on_media_source(move || {
            with_app(&w, |app| {
                let src = app.media.snapshot.lock().unwrap().source.clone();
                open_media_source(app, &src);
            })
        });
    }
    for (which, cmd) in [(0, MediaCommand::PlayPause), (1, MediaCommand::Next), (2, MediaCommand::Previous)] {
        let w = weak.clone();
        let f = move || with_app(&w, |app| app.media.send(cmd));
        match which {
            0 => ui.on_play_pause(f),
            1 => ui.on_next(f),
            _ => ui.on_previous(f),
        }
    }
    {
        let w = weak.clone();
        let me = ui.as_weak();
        ui.on_menu_request(move |target, index, x, y| {
            let Some(ui) = me.upgrade() else { return };
            with_app(&w, |app| open_menu(app, &ui, target.as_str(), index, x, y));
        });
    }
    {
        let w = weak.clone();
        ui.on_menu_action(move |id| {
            let id = id.to_string();
            if id == "quit" {
                let _ = slint::quit_event_loop();
                return;
            }
            with_app(&w, |app| menu_action(app, &id));
        });
    }
    {
        let w = weak.clone();
        ui.on_start_timer(move |m| {
            with_app(&w, |app| {
                app.timer = Some(Countdown { start: Instant::now(), total: Duration::from_secs(m.max(1) as u64 * 60) });
            })
        });
        let w = weak.clone();
        ui.on_stop_timer(move || with_app(&w, |app| app.timer = None));
        let w = weak.clone();
        ui.on_start_focus(move |m| {
            with_app(&w, |app| {
                app.focus = Some(Countdown { start: Instant::now(), total: Duration::from_secs(m.max(1) as u64 * 60) });
            })
        });
        let w = weak.clone();
        ui.on_end_focus(move || with_app(&w, |app| app.focus = None));
    }
    ui.on_open_notif_settings(|| user::open("ms-settings:privacy-notifications", None));
    {
        let w = weak.clone();
        ui.on_stash_use(move |k| {
            with_app(&w, |app| {
                let Some((id, kind, title)) = app.stash_ids.get(k as usize).cloned() else { return };
                app.stash.send(stash::Command::Use(id));
                if kind != stash::Kind::File {
                    app.alert = Some(Alert {
                        kind: 1,
                        title: "Copied".into(),
                        body: title,
                        image: app.stash_imgs.get(&id).cloned(),
                        until: Instant::now() + Duration::from_secs(2),
                    });
                }
            })
        });
        let w = weak.clone();
        ui.on_stash_remove(move |k| {
            with_app(&w, |app| {
                if let Some((id, _, _)) = app.stash_ids.get(k as usize) {
                    app.stash.send(stash::Command::Remove(*id));
                }
            })
        });
        let w = weak.clone();
        ui.on_stash_clear(move || with_app(&w, |app| app.stash.send(stash::Command::Clear)));
        let w = weak.clone();
        ui.on_todo_add(move |t| {
            with_app(&w, |app| {
                let t = t.trim().to_string();
                if !t.is_empty() {
                    app.todos.insert(0, Todo { text: t, done: false });
                    app.todos_dirty = true;
                }
            })
        });
        let w = weak.clone();
        ui.on_todo_toggle(move |k| {
            with_app(&w, |app| {
                if let Some(t) = app.todos.get_mut(k as usize) {
                    t.done = !t.done;
                    app.todos_dirty = true;
                }
            })
        });
        let w = weak.clone();
        ui.on_todo_remove(move |k| {
            with_app(&w, |app| {
                if (k as usize) < app.todos.len() {
                    app.todos.remove(k as usize);
                    app.todos_dirty = true;
                }
            })
        });
        let w = weak.clone();
        ui.on_notif_open(move |k| {
            with_app(&w, |app| {
                if let Some(n) = app.notes_shown.get(k as usize) {
                    if !n.aumid.is_empty() {
                        user::open(&format!("shell:AppsFolder\\{}", n.aumid), None);
                    }
                }
            })
        });
        let w = weak.clone();
        ui.on_notif_dismiss(move |k| {
            with_app(&w, |app| {
                if let Some(n) = app.notes_shown.get(k as usize) {
                    app.dismissed.insert(n.id);
                    notify::dismiss(n.id);
                    app.notes_key.clear();
                }
            })
        });
        let w = weak.clone();
        ui.on_notif_keep(move |k| {
            with_app(&w, |app| {
                if let Some(n) = app.notes_shown.get(k as usize) {
                    app.stash.send(stash::Command::Keep { title: n.title.clone(), body: n.body.clone(), app: n.app.clone() });
                }
            })
        });
        let w = weak.clone();
        ui.on_notif_clear(move || {
            with_app(&w, |app| {
                for n in &app.notes_shown {
                    app.dismissed.insert(n.id);
                    notify::dismiss(n.id);
                }
                app.notes_key.clear();
            })
        });
        let w = weak.clone();
        ui.on_cal_shift(move |d| {
            with_app(&w, |app| {
                app.cal_offset = if d == 0 { 0 } else { app.cal_offset + d };
            })
        });
        let w = weak.clone();
        ui.on_wp_opened(move || with_app(&w, |app| load_wallpapers(app, true)));
        let w = weak.clone();
        ui.on_wp_pick(move |i| {
            with_app(&w, |app| {
                if let Some(p) = app.wp_paths.get(i as usize).cloned() {
                    let lib = app.wp_lib.clone();
                    std::thread::spawn(move || {
                        if wallpaper::set(&p.to_string_lossy()) {
                            let cur = wallpaper::current_thumbnail(160, 90);
                            let mut l = lib.lock().unwrap();
                            l.current = cur;
                            l.rev += 1;
                        }
                    });
                    app.wp_next = Instant::now() + Duration::from_millis(800);
                }
            })
        });
        let w = weak.clone();
        ui.on_cal_add_event(move |t| {
            with_app(&w, |app| {
                let now = chrono::Local::now().naive_local();
                let hint = match orion_core::quickevent::parse(&t, now) {
                    Some(q) => {
                        let id = app.my_events.iter().map(|e| e.id).max().unwrap_or(0) + 1;
                        let hint = format!("Added {} · {}", q.title, q.start.format("%a %d %b %H:%M"));
                        app.my_events.push(MyEvent { id, title: q.title, start: q.start, end: q.end, all_day: q.all_day });
                        app.my_events.retain(|e| e.end > now - chrono::Duration::days(30));
                        save_events(&app.my_events);
                        app.my_rev += 1;
                        hint
                    }
                    None => "Try: Dentist Friday 3pm".to_string(),
                };
                for b in &app.bars {
                    b.ui.set_cal_hint(hint.clone().into());
                }
            })
        });
        let w = weak.clone();
        ui.on_cal_remove_event(move |id| {
            with_app(&w, |app| {
                app.my_events.retain(|e| e.id != id);
                save_events(&app.my_events);
                app.my_rev += 1;
            })
        });
        let w = weak.clone();
        ui.on_cal_add_link(move |url| {
            with_app(&w, |app| {
                let url = url.trim().to_string();
                let ok = url.starts_with("https://") || url.starts_with("webcal://") || url.starts_with("http://");
                let hint = if !ok {
                    "That isn't a calendar link".to_string()
                } else if app.cfg.calendar.links.contains(&url) {
                    "Already added".to_string()
                } else {
                    let mut new = app.cfg.clone();
                    new.calendar.links.push(url);
                    apply_new_config(app, new);
                    save_config(app);
                    "Calendar added, syncing…".to_string()
                };
                for b in &app.bars {
                    b.ui.set_cal_hint(hint.clone().into());
                }
            })
        });
        let w = weak.clone();
        ui.on_wp_add(move || {
            with_app(&w, |app| {
                let out = app.wp_added.clone();
                std::thread::spawn(move || {
                    if let Some(p) = wallpaper::pick_file() {
                        *out.lock().unwrap() = Some(p);
                    }
                });
            })
        });
        let w = weak.clone();
        let me = ui.as_weak();
        ui.on_tray_click(move |i, kind, x, y| {
            let Some(ui) = me.upgrade() else { return };
            let win = ui.window();
            let (pos, s) = (win.position(), win.scale_factor());
            let (sx, sy) = (pos.x + (x * s) as i32, pos.y + (y * s) as i32);
            with_app(&w, |app| {
                if let Some(icon) = app.tray_icons.get(i as usize) {
                    let k = match kind.as_str() {
                        "right" => tray::Click::Right,
                        "double" => tray::Click::Double,
                        _ => tray::Click::Left,
                    };
                    // Shift + right-click ends the program
                    let shift = orion_platform::win::user::shift_down();
                    if shift && matches!(k, tray::Click::Right) {
                        tray::quit(icon);
                    } else {
                        tray::click(icon, k, sx, sy);
                    }
                }
            });
        });
    }
    {
        let w = weak.clone();
        ui.on_ai_clicked(move || with_app(&w, |app| chat::toggle(app)));
    }
    ui.set_ai_ready(keys::has("anthropic") || keys::has("openai"));

    if let Ok(app) = shared.try_borrow() {
        apply_theme(&ui, &app.theme);
        apply_config_to_ui(&ui, &app.cfg);
        ui.set_glow(color(app.glow));
        ui.set_apps(slint::ModelRc::new(slint::VecModel::from(app.apps_model.clone())));
        ui.set_orion_start(app.cfg.shell.orion_start);
    }
    ui.show().expect("show window");
    Bar {
        ui,
        mon,
        hwnd: None,
        appbar: None,
        planner: RegionPlanner::default(),
        scale: mon.scale,
        rect: (0, 0, 0, 0),
        raised: false,
        hits: Vec::new(),
        peek: Vec::new(),
        switch: Vec::new(),
        switch_at: None,
        thumbs: Thumbs::default(),
        kb_on: false,
        start_focused: false,
        docked: false,
        hidden: false,
        away_since: None,
        hide_k: 0.0,
        hide_anim: None,
        prev_fg: None,
        looking: None,
        strip: None,
        pane: None,
        glass_set: None,
    }
}

fn launch(exe: &str) {
    if let Err(err) = std::process::Command::new(exe).spawn() {
        tracing::warn!("cannot launch {exe}: {err}");
    }
}

fn mi(id: &str, label: &str, icon: &str) -> MenuItem {
    MenuItem { id: id.into(), label: label.into(), icon: icon.into(), header: false, danger: false, checked: false, image: Default::default(), has_image: false }
}

fn header(label: &str, icon: &str) -> MenuItem {
    MenuItem { header: true, ..mi("", label, icon) }
}

fn open_menu(app: &mut App, ui: &BarWindow, target: &str, index: i32, x: f32, y: f32) {
    let mut items: Vec<MenuItem> = Vec::new();
    match target {
        "pill" => {
            items.push(mi("settings", "Orion settings", "settings"));
            items.push(MenuItem { checked: app.cfg.panel.do_not_disturb, ..mi("dnd", "Do not disturb", "moon") });
            items.push(mi("passthrough", "Hide for 8 seconds", "eye-off"));
            items.push(mi("prompter", "Teleprompter", "text"));
            let tb = if taskbar::is_hidden() { "Show Windows taskbar" } else { "Hide Windows taskbar" };
            items.push(mi("taskbar", tb, "taskbar"));
            if !app.cfg.appearance.show_memory {
                items.push(mi("show-memory", "Show memory", "chip"));
            }
            if let Some(v) = app.upd.lock().unwrap().ready.clone() {
                items.push(mi("update-restart", &format!("Restart to update ({v})"), "restart"));
            }
            items.push(MenuItem { danger: true, ..mi("quit", "Quit Orion", "power") });
        }
        "memory" => {
            items.push(header("Memory", "chip"));
            items.push(mi("taskmgr", "Open Task Manager", "activity"));
            items.push(MenuItem { danger: true, ..mi("hide-memory", "Remove from the bar", "eye-off") });
        }
        "status" => {
            items.push(header("Date & time", "clock"));
            items.push(mi("datetime", "Date and time settings", "calendar"));
            let w = if app.cfg.weather.town.trim().is_empty() { "Set weather town…" } else { "Change weather town…" };
            items.push(mi("weather-town", w, "cloud"));
            items.push(mi("sound", "Sound settings", "volume"));
        }
        "wallpaper" => {
            items.push(header("Wallpaper", "image"));
            items.push(mi("wp-change", "Change wallpaper…", "image"));
            items.push(mi("wp-add", "Add your own…", "plus"));
            items.push(mi("wp-settings", "Personalisation settings", "settings"));
            items.push(MenuItem { danger: true, ..mi("hide-wallpaper", "Remove from the bar", "eye-off") });
        }
        "start" => {
            items.push(header("Start", "taskbar"));
            items.push(mi("win-start", "Windows Start menu", "taskbar"));
            items.push(MenuItem { checked: app.cfg.shell.orion_start, ..mi("orion-start", "Use Orion's Start", "grid") });
            items.push(mi("win-settings", "Settings", "settings"));
            items.push(mi("taskmgr", "Task Manager", "activity"));
            items.push(mi("explorer", "File Explorer", "folder"));
        }
        "app" => {
            let Some(e) = app.entries.get(index as usize) else { return };
            let title = app.apps_model.get(index as usize).map(|a| a.title.to_string()).unwrap_or_default();
            items.push(header(&title, "window-plus"));
            items.push(mi("app-new", "New window", "window-plus"));
            items.push(if e.pinned { mi("app-unpin", "Unpin from the bar", "pin") } else { mi("app-pin", "Pin to the bar", "pin") });
            match e.hwnds.len() {
                0 => {}
                1 => items.push(MenuItem { danger: true, ..mi("app-close", "Close window", "close") }),
                _ => items.push(MenuItem { danger: true, ..mi("app-close", "Close all windows", "close") }),
            }
        }
        "more" => {
            // the apps that did not fit, with their own icons
            const SHOWN: usize = 14;
            let total = app.overflow.len();
            items.push(header(&format!("More apps ({total})"), "grid"));
            let rows: Vec<(String, bool, Option<Image>, String)> = app
                .overflow
                .iter()
                .take(SHOWN)
                .map(|(e, name, lnk)| (name.clone(), !e.hwnds.is_empty(), lnk.clone(), e.exe.clone()))
                .collect();
            for (k, (name, running, lnk, exe)) in rows.into_iter().enumerate() {
                let icon = lnk.or_else(|| {
                    app.icons
                        .entry(exe.to_lowercase())
                        .or_insert_with(|| apps::icon_rgba(&exe).map(|i| rgba_image(i.width, i.height, &i.rgba)))
                        .clone()
                });
                items.push(MenuItem {
                    image: icon.clone().unwrap_or_default(),
                    has_image: icon.is_some(),
                    checked: running,
                    ..mi(&format!("more-{k}"), &name, "grid")
                });
            }
            if total > SHOWN {
                items.push(MenuItem { header: true, ..mi("", &format!("and {} more, open them from Start", total - SHOWN), "") });
            }
        }
        _ => return,
    }
    app.menu_target = (target.to_string(), index);
    let width = ui.window().size().to_logical(ui.window().scale_factor()).width;
    ui.set_menu_items(slint::ModelRc::new(slint::VecModel::from(items)));
    ui.set_menu_x((x - 14.0).clamp(8.0, (width - MENU_W - 8.0).max(8.0)));
    ui.set_menu_y((y + 10.0).max(46.0));
    ui.set_menu_open(true);
}

fn menu_action(app: &mut App, id: &str) {
    match id {
        "settings" => settings::open(app, -1),
        "weather-town" => settings::open(app, 3),
        "update-restart" => restart_into_update(app),
        "wp-change" => {
            for b in &app.bars {
                b.ui.set_wp_card(2);
            }
            load_wallpapers(app, true);
        }
        "wp-add" => {
            let out = app.wp_added.clone();
            std::thread::spawn(move || {
                if let Some(p) = wallpaper::pick_file() {
                    *out.lock().unwrap() = Some(p);
                }
            });
        }
        "wp-settings" => user::open("ms-settings:personalization-background", None),
        "hide-wallpaper" => {
            let mut new = app.cfg.clone();
            new.appearance.show_wallpaper = false;
            apply_new_config(app, new);
            save_config(app);
        }
        "dnd" => {
            app.cfg.panel.do_not_disturb = !app.cfg.panel.do_not_disturb;
            save_config(app);
        }
        "passthrough" => {
            app.passthrough_until = Some(Instant::now() + Duration::from_secs(8));
            for b in &mut app.bars {
                if let Some(h) = b.hwnd {
                    overlay::set_region(h, &[], b.scale);
                }
            }
        }
        "taskbar" => {
            if taskbar::is_hidden() {
                taskbar::restore();
                app.cfg.shell.hide_taskbar = false;
            } else {
                taskbar::hide();
                app.cfg.shell.hide_taskbar = true;
            }
            save_config(app);
        }
        "taskmgr" => user::open("taskmgr.exe", None),
        "prompter" => prompter::toggle(app),
        "hide-memory" | "show-memory" => {
            app.cfg.appearance.show_memory = id == "show-memory";
            save_config(app);
        }
        "datetime" => user::open("ms-settings:dateandtime", None),
        "sound" => user::open("ms-settings:sound", None),
        "win-settings" => user::open("ms-settings:", None),
        "win-start" => apps::open_start(),
        "orion-start" => {
            app.cfg.shell.orion_start = !app.cfg.shell.orion_start;
            save_config(app);
            for b in &app.bars {
                b.ui.set_orion_start(app.cfg.shell.orion_start);
            }
        }
        "explorer" => user::open("explorer.exe", None),
        "app-new" | "app-pin" | "app-unpin" | "app-close" => {
            let i = app.menu_target.1;
            let Some(e) = app.entries.get(i as usize) else { return };
            let (exe, hwnds) = (e.exe.clone(), e.hwnds.clone());
            match id {
                "app-new" => launch(&exe),
                "app-close" => {
                    for h in hwnds {
                        user::close_window(h);
                    }
                }
                _ => {
                    // The bar starts out showing the Windows taskbar pins; the
                    // first change makes that list Orion's own.
                    if app.cfg.apps.from_taskbar {
                        app.cfg.apps.from_taskbar = false;
                        let mut list: Vec<String> = app.taskbar_pins.iter().map(|p| p.0.clone()).collect();
                        for p in &app.cfg.apps.pinned {
                            if !list.iter().any(|q| q.eq_ignore_ascii_case(p)) {
                                list.push(p.clone());
                            }
                        }
                        app.cfg.apps.pinned = list;
                    }
                    if id == "app-pin" {
                        if !app.cfg.apps.pinned.iter().any(|p| p.eq_ignore_ascii_case(&exe)) {
                            app.cfg.apps.pinned.push(exe);
                        }
                    } else {
                        app.cfg.apps.pinned.retain(|p| !p.eq_ignore_ascii_case(&exe));
                    }
                    save_config(app);
                    app.apps_key.clear();
                }
            }
        }
        other if other.starts_with("more-") => {
            let Some(k) = other[5..].parse::<usize>().ok() else { return };
            let Some((e, _, _)) = app.overflow.get(k) else { return };
            match e.hwnds.first() {
                Some(&h) => apps::activate(h),
                None => {
                    open_entry(e);
                    app.launching = Some((e.exe.clone(), Instant::now()));
                }
            }
        }
        other => tracing::debug!("menu action {other}"),
    }
}

/// Create/remove bars so there is exactly one per monitor, and refresh geometry.
fn sync_monitors(shared: &Shared) {
    let mons = monitors::list();
    let len = shared.borrow().bars.len();
    for (i, m) in mons.iter().enumerate() {
        if i >= len {
            let bar = make_bar(shared, *m, i);
            let mut app = shared.borrow_mut();
            app.bars.push(bar);
            // Push every text again so the new bar gets them.
            app.texts = Texts::default();
            app.outs_seen = Vec::new();
            app.launch_rev = 0;
            app.stash_rev = u64::MAX;
            app.todos_dirty = true;
            app.cal_key.3 = i32::MIN;
            app.agenda_key.0 = u64::MAX;
            app.notes_key.clear();
            app.picture_shown = false;
        } else {
            let mut app = shared.borrow_mut();
            let bar = &mut app.bars[i];
            if bar.mon != *m {
                bar.mon = *m;
                bar.planner.reset();
            }
        }
    }
    let mut app = shared.borrow_mut();
    while app.bars.len() > mons.len() {
        if let Some(mut b) = app.bars.pop() {
            if let Some(ab) = b.appbar.as_mut() {
                ab.release();
            }
            let _ = b.ui.hide();
        }
    }
    let reserve = app.cfg.shell.reserve_top && !app.cfg.shell.auto_hide;
    let game = app.game;
    let dock = app.cfg.shell.dock_bottom;
    for bar in &mut app.bars {
        prepare_bar(bar, reserve, game, dock);
    }
}

/// Idempotent: finds the HWND once it exists, styles it, places it over the
/// top of its monitor and reserves the strip. Never re-sends unchanged state.
fn prepare_bar(bar: &mut Bar, reserve_top: bool, game: bool, dock: bool) {
    let scale = bar.ui.window().scale_factor();
    bar.scale = if scale > 0.0 { scale } else { bar.mon.scale };
    let h_logical = overlay_height(bar.mon.h as f32 / bar.scale);
    let h_phys = (h_logical * bar.scale).round() as i32;
    if bar.docked != dock {
        bar.docked = dock;
        bar.planner.reset();
    }
    // docked: the overlay hangs from the bottom edge of the monitor
    let y_top = if dock { bar.mon.y + bar.mon.h - h_phys } else { bar.mon.y };
    bar.rect = (bar.mon.x, y_top, bar.mon.w, h_phys);
    let (x, y, w, h) = bar.rect;
    if bar.hwnd.is_none() {
        bar.hwnd = hwnd_of(&bar.ui);
        if let Some(hw) = bar.hwnd {
            overlay::setup(hw, x, y, w, h);
            if game {
                overlay::set_visible(hw, false);
            }
        }
    }
    let Some(hw) = bar.hwnd else { return };
    overlay::enforce(hw, x, y, w, h);
    // The pill is centred in the UI's own width. If that ever differs from
    // the monitor width (rounding, or a DPI change the UI missed) the pill
    // sits off-centre, so make the two agree and say so in the log.
    let sz = bar.ui.window().size();
    if (sz.width as i32, sz.height as i32) != (w, h) {
        tracing::info!("bar window size {}x{} differs from monitor {}x{}; resizing the UI to match", sz.width, sz.height, w, h);
        bar.ui.window().set_size(slint::PhysicalSize::new(w.max(1) as u32, h.max(1) as u32));
    }
    if reserve_top {
        if bar.appbar.is_none() {
            bar.appbar = AppBar::new();
        }
        if let Some(ab) = bar.appbar.as_mut() {
            let strip = (RESERVE_H * bar.scale).round() as i32;
            if dock {
                ab.reserve_edge(bar.mon.x, bar.mon.y + bar.mon.h - strip, w, strip, true);
            } else {
                ab.reserve_edge(x, y, w, strip, false);
            }
        }
    } else if let Some(mut ab) = bar.appbar.take() {
        ab.release();
    }
}

/// Auto-hide: slide the bar away when the pointer has been off it for a
/// moment and nothing is open; bring it back at the top edge or when
/// something opens.
fn auto_hide_step(bar: &mut Bar, on: bool, now: Instant) {
    let want_hidden = if !on {
        bar.away_since = None;
        false
    } else {
        let u = &bar.ui;
        let busy = u.get_start_open() || u.get_pill_open() || u.get_qs_open() || u.get_menu_open() || u.get_wins_open()
            || u.get_switch_open() || u.get_settings_open() || u.get_cards_open() || bar.kb_on;
        let (cx, cy) = user::cursor();
        let on_mon = cx >= bar.mon.x && cx < bar.mon.x + bar.mon.w && cy >= bar.mon.y && cy < bar.mon.y + bar.mon.h;
        let (lx, ly) = ((cx - bar.rect.0) as f32 / bar.scale, (cy - bar.rect.1) as f32 / bar.scale);
        let at_edge = on_mon && if bar.docked { cy >= bar.mon.y + bar.mon.h - 2 } else { cy <= bar.mon.y + 1 };
        // over the islands or the band they sit in
        let (mut x0, mut x1) = (f32::MAX, f32::MIN);
        let mut bottom = 0.0f32;
        for h in bar.hits.iter().filter(|h| h.w > 0.5 && h.h > 0.5) {
            x0 = x0.min(h.x);
            x1 = x1.max(h.x + h.w);
            bottom = bottom.max(h.y + h.h);
        }
        let over = on_mon && !bar.hidden && ly >= 0.0 && ly <= bottom + 12.0 && lx >= x0 - 24.0 && lx <= x1 + 24.0;
        if busy || over || at_edge {
            bar.away_since = None;
            false
        } else {
            let since = *bar.away_since.get_or_insert(now);
            bar.hidden || now.duration_since(since) > Duration::from_millis(700)
        }
    };
    if want_hidden != bar.hidden {
        bar.hidden = want_hidden;
        bar.ui.set_bar_hidden(want_hidden);
        bar.planner.reset();
        bar.hide_anim = Some((now, bar.hide_k, if want_hidden { 1.0 } else { 0.0 }));
    }
    // the same ease-in-out and 320 ms as the islands' own slide
    if let Some((t0, from, to)) = bar.hide_anim {
        let p = (now.duration_since(t0).as_secs_f32() / 0.32).clamp(0.0, 1.0);
        let e = if p < 0.5 { 2.0 * p * p } else { 1.0 - (2.0 - 2.0 * p).powi(2) / 2.0 };
        bar.hide_k = from + (to - from) * e;
        if p >= 1.0 {
            bar.hide_anim = None;
        }
        if let (Some(s), Some(h)) = (bar.strip.as_mut(), bar.hwnd) {
            let hgt = (RESERVE_H * bar.scale).round() as i32;
            let off = (hgt as f32 * bar.hide_k) as i32;
            s.slide(if bar.docked { bar.rect.1 + bar.rect.3 - hgt + off } else { bar.rect.1 - off }, Some(h));
        }
    }
}

/// Let the overlay take the keyboard (Start's search box, the to-do box), or
/// give it back to the window that had it.
fn keyboard(bar: &mut Bar, on: bool) {
    if bar.kb_on == on {
        return;
    }
    bar.kb_on = on;
    let Some(h) = bar.hwnd else { return };
    if on {
        let fg = apps::foreground();
        bar.prev_fg = (fg != h && fg != 0).then_some(fg);
        bar.start_focused = false;
        overlay::set_activatable(h, true);
        overlay::take_focus(h);
    } else {
        overlay::set_activatable(h, false);
        if overlay::has_focus(h) {
            if let Some(p) = bar.prev_fg.take() {
                apps::activate(p);
            }
        }
        bar.prev_fg = None;
        bar.start_focused = false;
    }
}

/// Install the Windows-key hook only while Orion's Start is wanted and no
/// game is running (anti-cheat software watches for keyboard hooks).
fn update_winkey(app: &mut App) {
    let (win, tab) = (app.cfg.shell.orion_start, app.cfg.shell.alt_tab);
    let want = (win || tab) && !app.game;
    if app.cfg.shell.admin_helper {
        helper::connect_in_background();
        if helper::connected() {
            // the helper's hook sees keys in admin apps too; ours would double up
            if winkey::installed() {
                winkey::uninstall();
            }
            helper::set_hook(want, win, tab);
            return;
        }
        // installed but not running: start its task (no prompt), now and then
        if helper::is_installed() && app.helper_try.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            app.helper_try = Some(Instant::now());
            std::thread::spawn(|| {
                let ok = helper::start_task();
                tracing::info!("admin helper task start: {ok}");
            });
        }
    }
    winkey::set_modes(win, tab);
    if want && !winkey::installed() {
        winkey::install();
    } else if !want && winkey::installed() {
        winkey::uninstall();
    }
}

/// 30 Hz: follow the islands' target rectangles with the window region, and
/// close menus/panels when the user clicks somewhere else.
fn tick_region(shared: &Shared) {
    let Ok(mut app) = shared.try_borrow_mut() else { return };
    let app = &mut *app;
    let (reserve, game) = (app.cfg.shell.reserve_top && !app.cfg.shell.auto_hide, app.game);
    let dock = app.cfg.shell.dock_bottom;
    let auto_hide = app.cfg.shell.auto_hide && !game;
    let now = Instant::now();
    // the sung part of the lyric line, every frame (only with Follow along:
    // otherwise the whole line shows and nothing needs redrawing)
    if let Some((start, end, playing)) = app.lyric_span.filter(|_| app.cfg.panel.lyrics_follow) {
        let pos = app.media_pos.0 + if playing { now.duration_since(app.media_pos.1).as_millis() as u64 } else { 0 };
        let k = ((pos + 200).saturating_sub(start) as f32 / (end - start) as f32).clamp(0.0, 1.0);
        let k = (k * 200.0).round() / 200.0;
        for b in &app.bars {
            if (b.ui.get_lyric_prog() - k).abs() > 0.001 {
                b.ui.set_lyric_prog(k);
            }
        }
    }
    if let Some(t) = app.passthrough_until {
        if now < t {
            return;
        }
        app.passthrough_until = None;
        for b in &mut app.bars {
            b.planner.reset();
        }
    }
    for bar in &mut app.bars {
        if bar.hwnd.is_none() {
            prepare_bar(bar, reserve, game, dock);
            continue;
        }
        let win_h = bar.rect.3 as f32 / bar.scale;
        let rects: Vec<Hit> = bar
            .ui
            .get_hit_rects()
            .iter()
            .map(|r| {
                // docked: the UI is drawn upside down, so its rectangles are
                // mirrored about the middle of the window
                let y = if bar.docked { win_h - r.y - r.h } else { r.y };
                Hit { x: r.x, y, w: r.w, h: r.h, r: r.r }
            })
            .collect();
        if let (Some(region), Some(h)) = (bar.planner.update(&rects, now), bar.hwnd) {
            overlay::set_region(h, &region, bar.scale);
            if let Some(p) = bar.pane.as_ref() {
                // round shapes only: not the thin strips that join islands
                let shapes: Vec<Hit> = region.iter().filter(|r| r.r >= 6.0).cloned().collect();
                p.set_shape(&shapes, bar.scale);
            }
        }
        bar.hits = rects;
        auto_hide_step(bar, auto_hide, now);
        // peeks and cards must show above Settings and the chat, which are
        // their own topmost windows: rise once when one opens
        let cards = bar.ui.get_cards_open();
        if cards && !bar.raised {
            if let Some(h) = bar.hwnd {
                overlay::raise(h);
            }
        }
        bar.raised = cards;
        sync_thumbs(bar);
        if !bar.ui.get_wins_open() {
            if let Some(s) = bar.looking.take() {
                apps::put_back(s);
            }
        }
        // Keyboard for Start and the to-do box; both let go when another
        // window takes the keyboard.
        let want = bar.ui.get_start_open() || bar.ui.get_home_typing();
        keyboard(bar, want);
        if bar.kb_on {
            if let Some(h) = bar.hwnd {
                if overlay::has_focus(h) {
                    bar.start_focused = true;
                } else if bar.start_focused {
                    bar.prev_fg = None;
                    if bar.ui.get_start_open() {
                        bar.ui.invoke_close_start();
                    }
                    bar.ui.invoke_home_blur();
                    keyboard(bar, false);
                }
            }
        }
    }

    // The Windows key, tapped alone, toggles Start on the screen with the pointer.
    if (winkey::take_tap() | helper::take_tap()) && !app.game {
        let (cx, cy) = user::cursor();
        let on_screen = |b: &&Bar| cx >= b.mon.x && cx < b.mon.x + b.mon.w && cy >= b.mon.y && cy < b.mon.y + b.mon.h;
        if let Some(b) = app.bars.iter().find(on_screen).or(app.bars.first()) {
            if b.ui.get_start_open() {
                b.ui.invoke_close_start();
            } else {
                b.ui.set_start_open(true);
            }
        }
    }

    tick_switcher(app);

    // A click outside every island closes open menus and panels (the
    // overlay never sees those clicks, they go to the app underneath).
    let anything_open = app.bars.iter().any(|b| {
        let u = &b.ui;
        u.get_menu_open() || u.get_pill_open() || u.get_qs_open() || u.get_start_open() || u.get_wins_open() || u.get_switch_open()
    });
    let down = anything_open && user::mouse_down();
    if down && !app.mouse_was_down {
        let (cx, cy) = user::cursor();
        let inside = app.bars.iter().any(|b| {
            let lx = (cx - b.rect.0) as f32 / b.scale;
            let ly = (cy - b.rect.1) as f32 / b.scale;
            b.hits.iter().any(|r| !r.is_empty() && lx >= r.x && lx <= r.x + r.w && ly >= r.y && ly <= r.y + r.h)
        });
        if !inside {
            for b in &app.bars {
                b.ui.invoke_close_menu();
                b.ui.set_pill_open(false);
                b.ui.set_panel_view(0);
                b.ui.set_qs_open(false);
                b.ui.invoke_hide_wins();
                b.ui.set_switch_open(false);
                if b.ui.get_start_open() {
                    b.ui.invoke_close_start();
                }
            }
        }
    }
    app.mouse_was_down = down;

    // Speaker level for the waveform: live while sound is audible, with a
    // short hold so gaps between words or beats do not freeze it.
    let level = app.meter.level();
    if level > 0.015 {
        app.sound_until = now + Duration::from_millis(500);
    }
    let live = now < app.sound_until;
    let q = (level * 10.0).round() / 10.0;
    if live != app.sound_live || (live && (q - app.sound_level).abs() > 0.05) {
        app.sound_live = live;
        app.sound_level = q;
        for b in &app.bars {
            b.ui.set_sound_live(live);
            b.ui.set_sound_level(q);
        }
    }
}

fn fmt_mmss(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn ago(secs: i64) -> String {
    match secs {
        s if s < 60 => "now".into(),
        s if s < 3600 => format!("{} min", s / 60),
        s if s < 86400 => format!("{} h", s / 3600),
        s => format!("{} d", s / 86400),
    }
}

/// The pill's time: "until 14:30" while more than 5 minutes are left, then
/// a countdown.
fn pill_time(left: Duration) -> String {
    if left > Duration::from_secs(300) {
        format!("until {}", clock_in(left))
    } else {
        fmt_mmss(left.as_millis() as u64 + 999)
    }
}

fn clock_in(d: Duration) -> String {
    (chrono::Local::now() + chrono::Duration::from_std(d).unwrap_or_default()).format("%H:%M").to_string()
}

/// The weather view's model: words and numbers as shown.
fn weather_models(w: &weather::Weather, f: bool) -> (WxNow, Vec<WxHour>, Vec<WxDay>) {
    let deg = |t: i32| format!("{t}°");
    let compass = |d: i32| ["N", "NE", "E", "SE", "S", "SW", "W", "NW"][(((d as f32 + 22.5).rem_euclid(360.0)) / 45.0) as usize % 8];
    let (hi, lo) = w.days.first().map(|d| (d.2, d.1)).unwrap_or((w.temp, w.temp));
    let uv_words = match w.uv {
        u if u < 3.0 => "Low",
        u if u < 6.0 => "Moderate",
        u if u < 8.0 => "High",
        u if u < 11.0 => "Very high",
        _ => "Extreme",
    };
    let _ = f;
    let wind_unit = "km/h";
    let vis_words = match w.visibility {
        v if v >= 20.0 => "Clear view",
        v if v >= 10.0 => "Good",
        v if v >= 4.0 => "Moderate",
        _ => "Poor",
    };
    let press_words = match w.pressure {
        p if p >= 1020 => "High, settled",
        p if p >= 1005 => "Normal",
        _ => "Low, unsettled",
    };
    let cloud_words = match w.cloud {
        c if c >= 90 => "Overcast",
        c if c >= 60 => "Mostly cloudy",
        c if c >= 30 => "Partly cloudy",
        _ => "Mostly clear",
    };
    // sun: next sunrise or sunset
    let now = chrono::Local::now().format("%H:%M").to_string();
    let (sun, sun_sub) = if !w.sunrise.is_empty() && now < w.sunrise {
        (w.sunrise.clone(), "Rises".to_string())
    } else if !w.sunset.is_empty() && now < w.sunset {
        (w.sunset.clone(), "Sets".to_string())
    } else {
        (w.sunrise.clone(), "Rises tomorrow".to_string())
    };
    let wx = WxNow {
        town: w.town.clone().into(),
        temp: deg(w.temp).into(),
        words: weather::words_of(w.code).into(),
        line: format!("Feels like {}  ·  H {}  L {}", deg(w.feels), deg(hi), deg(lo)).into(),
        sky: sky_index(w.sky),
        day: w.is_day,
        wind: format!("{} {wind_unit}", w.wind).into(),
        wind_sub: format!("{} · gusts {}", compass(w.wind_dir), w.gusts).into(),
        wind_deg: w.wind_dir as f32,
        humidity: format!("{}%", w.humidity).into(),
        humidity_sub: format!("Dew point {}", deg(w.dew)).into(),
        uv: format!("{:.0}", w.uv).into(),
        uv_sub: uv_words.into(),
        uv_frac: (w.uv / 11.0).clamp(0.0, 1.0),
        rain: format!("{}%", w.rain_chance).into(),
        rain_sub: format!("{:.1} mm expected", w.rain_today).into(),
        visibility: format!("{:.0} km", w.visibility).into(),
        visibility_sub: vis_words.into(),
        pressure: format!("{} hPa", w.pressure).into(),
        pressure_sub: press_words.into(),
        cloud: format!("{}%", w.cloud).into(),
        cloud_sub: cloud_words.into(),
        sun: sun.into(),
        sun_sub: sun_sub.into(),
        sun_frac: 0.0,
    };
    let (tmin, tmax) = w.hours.iter().fold((i32::MAX, i32::MIN), |(a, b), h| (a.min(h.1), b.max(h.1)));
    let span = (tmax - tmin).max(1) as f32;
    let hours = w
        .hours
        .iter()
        .enumerate()
        .map(|(i, h)| WxHour {
            label: if i == 0 { "Now".into() } else { format!("{}h", h.0).into() },
            temp: deg(h.1).into(),
            y: (h.1 - tmin) as f32 / span,
            sky: sky_index(h.2),
            day: h.3,
        })
        .collect();
    let (wmin, wmax) = w.days.iter().fold((i32::MAX, i32::MIN), |(a, b), d| (a.min(d.1), b.max(d.2)));
    let wspan = (wmax - wmin).max(1) as f32;
    let days = w
        .days
        .iter()
        .enumerate()
        .map(|(i, d)| WxDay {
            name: if i == 0 {
                "Today".into()
            } else {
                // the locale's short day name: a date in a week starting on Monday 2024-01-01
                sysinfo::format_date(2024, 1, 1 + d.0, "ddd").into()
            },
            sky: sky_index(d.3),
            rain: if d.4 >= 20 { format!("{}%", d.4).into() } else { SharedString::new() },
            lo: deg(d.1).into(),
            hi: deg(d.2).into(),
            a: (d.1 - wmin) as f32 / wspan,
            b: (d.2 - wmin) as f32 / wspan,
            now: if i == 0 { ((w.temp - wmin) as f32 / wspan).clamp(0.0, 1.0) } else { -1.0 },
        })
        .collect();
    (wx, hours, days)
}

/// 199 KB, 3.4 MB
fn human_size(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / (1u64 << 20) as f64),
        n if n >= 1 << 10 => format!("{} KB", n >> 10),
        n => format!("{n} B"),
    }
}

fn sky_index(s: Sky) -> i32 {
    match s {
        Sky::Clear => 0,
        Sky::PartlyCloudy => 1,
        Sky::Cloudy => 2,
        Sky::Fog => 3,
        Sky::Rain => 4,
        Sky::Snow => 5,
        Sky::Storm => 6,
    }
}

fn logo_image(cache: &mut HashMap<String, Image>, n: &Notif) -> Option<Image> {
    let l = n.logo.as_ref()?;
    Some(cache.entry(n.app.clone()).or_insert_with(|| rgba_image(l.width, l.height, &l.rgba)).clone())
}

/// 4 Hz: clock, memory, battery, media, weather, notifications, timers.
/// The time as the settings ask: Windows' own short format, or 12 or 24
/// hours, with or without seconds.
fn clock_text(cfg: &Config) -> String {
    let secs = cfg.appearance.clock_seconds;
    let pic = match (cfg.appearance.clock_hours.as_str(), secs) {
        ("12", false) => "h:mm tt",
        ("12", true) => "h:mm:ss tt",
        ("24", false) => "HH:mm",
        ("24", true) => "HH:mm:ss",
        (_, s) => {
            // Automatic: 12 hours if Windows shows AM/PM here.
            if sysinfo::time_text("tt").is_empty() {
                if s { "HH:mm:ss" } else { "HH:mm" }
            } else if s {
                "h:mm:ss tt"
            } else {
                "h:mm tt"
            }
        }
    };
    sysinfo::time_text(pic)
}

/// Pushes only what changed.
fn tick_texts(shared: &Shared) {
    let Ok(mut app) = shared.try_borrow_mut() else { return };
    let app = &mut *app;
    if app.game {
        return;
    }
    let now = Instant::now();
    let hour: u32 = sysinfo::time_text("H").parse().unwrap_or(12);
    let hello = match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    };
    let name = app.name.lock().unwrap().clone().unwrap_or_default();
    let mut t = Texts {
        time: clock_text(&app.cfg),
        date_short: sysinfo::date_text("ddd d"),
        date_long: sysinfo::date_text("dddd d MMMM"),
        greeting: if name.is_empty() { hello.to_string() } else { format!("{hello}, {name}") },
        ..Default::default()
    };
    if let Some(b) = power::battery() {
        t.battery = format!("{}%", b.percent);
        t.battery_frac = b.percent as f32 / 100.0;
        t.charging = b.charging;
        t.saver = b.saver;
        t.battery_sub = match (b.charging, b.secs_left) {
            (true, _) if b.percent >= 100 => "Fully charged".into(),
            (true, _) => "Charging".into(),
            (false, Some(s)) => format!("{} h {:02} min left", s / 3600, s % 3600 / 60),
            (false, None) => "On battery".into(),
        };
    }
    if let Some(m) = sysinfo::memory() {
        t.mem_visible = app.cfg.appearance.show_memory;
        t.mem_pct = format!("{}%", m.percent);
        t.mem_used = format!("{:.1} GB", m.used_bytes as f64 / (1u64 << 30) as f64);
        t.mem_frac = m.percent as f32 / 100.0;
        t.mem_total = format!("of {:.0} GB in use", m.total_bytes as f64 / (1u64 << 30) as f64);
    }

    // ---- media ----
    let snap = app.media.snapshot.lock().unwrap().clone();
    if snap.position_ms != app.media_pos.0 {
        app.media_pos = (snap.position_ms, now);
    }
    let mut new_art = false;
    if snap.track_rev != app.media_rev {
        app.media_rev = snap.track_rev;
        app.artwork = snap.artwork.as_ref().map(|a| rgba_image(a.width, a.height, &a.rgba));
        app.artwork_soft = snap.artwork.as_ref().map(|a| soften(a.width, a.height, &a.rgba));
        if let Some(a) = &snap.artwork {
            let (h, s, _) = rgb_to_hsl(a.accent.0, a.accent.1, a.accent.2);
            app.glow = hsl(h, (s * 0.7).min(0.5), 0.30, 255);
        }
        new_art = true;
    }
    let pos = app.media_pos.0 + if snap.playing { now.duration_since(app.media_pos.1).as_millis() as u64 } else { 0 };
    t.has_media = snap.has_session && !snap.title.is_empty();
    t.title = snap.title.clone();
    t.artist = snap.artist.clone();
    t.playing = snap.playing;
    t.elapsed = fmt_mmss(pos.min(snap.duration_ms.max(pos)));
    // synced lyrics: the line being sung and the two after it
    if !(t.has_media && app.cfg.panel.lyrics) {
        app.lyric_span = None;
    }
    if t.has_media && app.cfg.panel.lyrics {
        let key = (snap.title.clone(), snap.artist.clone());
        if key != app.lyrics_asked {
            app.lyrics.want(&key.0, &key.1, snap.duration_ms);
            app.lyrics_asked = key.clone();
        }
        let st = app.lyrics.state.lock().unwrap();
        app.lyric_span = None;
        if st.key == key && !st.lines.is_empty() {
            let l = &st.lines;
            let at = |i: usize| l.get(i).map(|x| if x.1.is_empty() { "♪".to_string() } else { x.1.clone() }).unwrap_or_default();
            match orion_core::lrc::current(l, pos + 200) {
                Some(i) => {
                    let start = l[i].0;
                    let end = l.get(i + 1).map(|x| x.0).unwrap_or(start + 4000).max(start + 1);
                    // a line's words fill about 85% of its time; the rest is breath
                    let end = start + ((end - start) as f32 * 0.85) as u64;
                    app.lyric_span = Some((start, end.max(start + 1), snap.playing));
                    t.lyric_a = at(i);
                    t.lyric_b = at(i + 1);
                    t.lyric_c = at(i + 2);
                }
                None => {
                    t.lyric_a = "♪".into();
                    t.lyric_b = at(0);
                    t.lyric_c = at(1);
                }
            }
        }
    }
    t.progress = if snap.duration_ms > 0 { (pos as f32 / snap.duration_ms as f32).clamp(0.0, 1.0) } else { 0.0 };
    // Round so a paused or unknown track does not cause redraws.
    t.progress = (t.progress * 400.0).round() / 400.0;

    // ---- weather ----
    if let Some(w) = app.weather.lock().unwrap().current.clone() {
        if app.wx_shown.as_ref() != Some(&w) {
            let (wx, hours, days) = weather_models(&w, app.cfg.weather.units == "fahrenheit");
            for b in &app.bars {
                b.ui.set_wx(wx.clone());
                b.ui.set_wx_hours(slint::ModelRc::new(slint::VecModel::from(hours.clone())));
                b.ui.set_wx_days(slint::ModelRc::new(slint::VecModel::from(days.clone())));
            }
            app.wx_shown = Some(w.clone());
        }
        t.has_weather = true;
        t.weather_temp = format!("{}°", w.temp);
        t.weather_sky = sky_index(w.sky);
        t.weather_day = w.is_day;
    }

    // ---- timer and focus ----
    let mut timer_done = false;
    if let Some(c) = &app.timer {
        let left = c.left(now);
        if left.is_zero() {
            timer_done = true;
        } else {
            t.timer_active = true;
            t.timer_text = fmt_mmss(left.as_millis() as u64 + 999);
            t.pill_time = pill_time(left);
            t.timer_frac = c.frac(now);
        }
    }
    if timer_done {
        app.timer = None;
        user::chime();
        app.alert = Some(Alert {
            kind: 2,
            title: "Timer done".into(),
            body: "Time's up".into(),
            image: None,
            until: now + Duration::from_secs(8),
        });
    }
    if let Some(c) = &app.focus {
        let left = c.left(now);
        if left.is_zero() {
            app.focus = None;
        } else {
            t.focus_active = true;
            t.focus_until = clock_in(left);
            if !t.timer_active {
                t.pill_time = pill_time(left);
            }
            t.focus_frac = c.frac(now);
        }
    }
    let quiet = app.cfg.panel.do_not_disturb || app.focus.is_some();

    // ---- notifications ----
    let notes = app.notes.lock().unwrap().clone();
    t.notif_denied = notes.status == notify::Status::Denied;
    let fresh: Vec<&Notif> = notes.items.iter().filter(|n| !app.seen.contains(&n.id)).collect();
    if notes.status == notify::Status::Allowed {
        let unix_now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        if app.notes_primed && !quiet {
            // one-time codes go to the Stash, and the pill says so
            for n in fresh.iter().filter(|n| unix_now - n.time < 120) {
                if let Some(code) = orion_core::otp::find_code(&format!("{}\n{}", n.title, n.body)) {
                    app.stash.send(stash::Command::Code { code: code.clone(), app: n.app.clone() });
                    let shown = if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]) } else { code.clone() };
                    app.alert = Some(Alert {
                        kind: 1,
                        title: format!("Code {shown}"),
                        body: format!("{} · in your Stash, click it there to copy", n.app),
                        image: logo_image(&mut app.logos, n),
                        until: now + alert_for(&app.cfg) + Duration::from_secs(5),
                    });
                }
            }
            if let Some(n) = fresh.iter().find(|n| unix_now - n.time < 30 && orion_core::otp::find_code(&format!("{}\n{}", n.title, n.body)).is_none()) {
                let body = if n.body.is_empty() { n.app.clone() } else { format!("{} · {}", n.app, n.body) };
                app.alert = Some(Alert {
                    kind: 1,
                    title: n.title.clone(),
                    body,
                    image: logo_image(&mut app.logos, n),
                    until: now + alert_for(&app.cfg),
                });
            }
        }
        for n in &notes.items {
            app.seen.insert(n.id);
        }
        app.notes_primed = true;
        app.dismissed.retain(|id| notes.items.iter().any(|n| n.id == *id));
        let shown: Vec<Notif> = notes.items.iter().filter(|n| !app.dismissed.contains(&n.id)).cloned().collect();
        let key: Vec<(u32, String)> = shown.iter().map(|n| (n.id, ago(unix_now - n.time))).collect();
        if key != app.notes_key {
            let items: Vec<NotifItem> = shown
                .iter()
                .zip(&key)
                .map(|(n, (_, a))| {
                    let logo = logo_image(&mut app.logos, n);
                    NotifItem {
                        app: n.app.clone().into(),
                        title: n.title.clone().into(),
                        body: n.body.clone().into(),
                        ago: a.clone().into(),
                        has_logo: logo.is_some(),
                        logo: logo.unwrap_or_default(),
                    }
                })
                .collect();
            // a new notification puts the stack back above the player
            let fresh = shown.iter().any(|n| !app.notes_shown.iter().any(|o| o.id == n.id));
            if fresh {
                for b in &app.bars {
                    b.ui.set_media_first(false);
                }
            }
            app.notes_key = key;
            app.notes_shown = shown;
            for b in &app.bars {
                b.ui.set_notifs(slint::ModelRc::new(slint::VecModel::from(items.clone())));
                b.ui.set_notifs_top(slint::ModelRc::new(slint::VecModel::from(items.iter().take(3).cloned().collect::<Vec<_>>())));
            }
        }
    }

    // ---- the peek: an alert if one is showing, else what hover shows ----
    if app.alert.as_ref().is_some_and(|a| now >= a.until) {
        app.alert = None;
    }
    let mut peek_image: Option<Image> = None;
    if let Some(a) = &app.alert {
        t.notif_peek = true;
        t.peek_kind = a.kind;
        t.peek_title = a.title.clone();
        t.peek_body = a.body.clone();
        peek_image = a.image.clone();
    } else if t.has_media {
        t.peek_kind = 0;
        t.peek_title = t.title.clone();
        t.peek_body = if t.artist.is_empty() { t.elapsed.clone() } else { t.artist.clone() };
    } else if t.timer_active {
        t.peek_kind = 2;
        t.peek_title = format!("{} left", t.timer_text);
        t.peek_body = "Timer".into();
    } else {
        t.peek_kind = 3;
        t.peek_title = t.date_long.clone();
        t.peek_body = if t.has_weather {
            let town = app.weather.lock().unwrap().current.as_ref().map(|w| w.town.clone()).unwrap_or_default();
            format!("{} in {}", t.weather_temp, town)
        } else {
            t.time.clone()
        };
    }

    // you, quick settings, Start
    t.user_initial = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "·".into());
    t.user_name = if name.is_empty() { "You".into() } else { name.clone() };
    t.dnd = app.cfg.panel.do_not_disturb;
    t.quiet = app.cfg.panel.do_not_disturb || app.focus.is_some();
    if app.quiet_was && !t.quiet {
        app.alert = Some(Alert {
            kind: 2,
            title: "Focus finished".into(),
            body: "Notifications are back on".into(),
            image: None,
            until: now + Duration::from_secs(5),
        });
    }
    app.quiet_was = t.quiet;
    let mut qs = app.qs.state.lock().unwrap().clone();
    if qs.outputs != app.outs_seen {
        app.outs_seen = qs.outputs.clone();
        let items: Vec<OutDev> = qs.outputs.iter().map(|d| OutDev { name: d.name.as_str().into(), current: d.current }).collect();
        for b in &app.bars {
            b.ui.set_outs(slint::ModelRc::new(slint::VecModel::from(items.clone())));
        }
    }
    // brightness: read again whenever the control centre opens
    let qs_open_now = app.bars.iter().any(|b| b.ui.get_qs_open());
    if qs_open_now && !app.qs_was_open {
        app.qs.send(QsCommand::RefreshBrightness);
    }
    app.qs_was_open = qs_open_now;
    let bright = match app.bright_override {
        Some((v, until)) if Instant::now() < until => Some(v),
        _ => qs.brightness,
    };
    for b in &app.bars {
        if b.ui.get_has_brightness() != bright.is_some() {
            b.ui.set_has_brightness(bright.is_some());
        }
        if let Some(v) = bright {
            if (b.ui.get_brightness() - v).abs() > 0.004 {
                b.ui.set_brightness(v);
            }
        }
    }
    let vn = *app.vol_now.lock().unwrap();
    if vn.rev > 0 {
        qs.volume = vn.level;
        qs.muted = vn.muted;
    }
    let ours = matches!(app.vol_override, Some((_, until)) if now < until);
    if vn.rev != app.vol_rev {
        app.vol_rev = vn.rev;
        // changed by the volume keys or another app (not our own slider):
        // the pill shows the level for a moment
        let qs_open = app.bars.iter().any(|b| b.ui.get_qs_open());
        if !ours && !qs_open && !app.game && app.alert.as_ref().is_none_or(|a| a.kind == 5) {
            let pct = (vn.level * 100.0).round() as i32;
            app.alert = Some(Alert {
                kind: 5,
                title: if vn.muted { "Muted".into() } else { format!("Volume {pct}%") },
                body: String::new(),
                image: None,
                until: now + Duration::from_millis(1600),
            });
        }
    }
    t.volume = match app.vol_override {
        Some((v, until)) if now < until => v,
        _ => qs.volume,
    };
    t.muted = qs.muted;
    t.mic_present = qs.mic_present;
    t.mic_muted = qs.mic_muted;
    t.wifi_present = qs.wifi_present;
    t.wifi_on = qs.wifi_on;
    t.wifi_sub = if !qs.wifi_on {
        "Off".into()
    } else if qs.ssid.is_empty() {
        if qs.online { "Wired".into() } else { "Not connected".into() }
    } else {
        qs.ssid.clone()
    };
    t.wifi_bars = if qs.wifi_on && !qs.ssid.is_empty() { qs.bars as i32 } else { -1 };
    t.bt_present = qs.bt_present;
    t.bt_on = qs.bt_on;
    if app.armed.as_ref().is_some_and(|(_, until)| now >= *until) {
        app.armed = None;
    }
    t.start_armed = app.armed.as_ref().map(|a| a.0.clone()).unwrap_or_default();
    t.timer_done = app.alert.as_ref().is_some_and(|a| a.kind == 2);
    tick_lists(app);
    tick_memory_card(app);
    tick_tray(app);
    tick_wallpaper_pill(app);
    if settings::is_open(app) {
        // opening the pill or a game coming up folds the settings away
        if app.game || app.bars.iter().any(|b| b.ui.get_pill_open() || b.ui.get_start_open()) {
            settings::close(app);
        } else {
            settings::place(app);
        }
    }
    chat::tick(app);
    prompter::tick(app);

    let old = std::mem::replace(&mut app.texts, t.clone());
    for bar in &app.bars {
        let ui = &bar.ui;
        macro_rules! push {
            ($field:ident, $setter:ident) => {
                if old.$field != t.$field {
                    ui.$setter(t.$field.clone().into());
                }
            };
        }
        push!(time, set_time_text);
        push!(date_short, set_date_short);
        push!(date_long, set_date_long);
        push!(greeting, set_greeting);
        push!(battery, set_battery_text);
        push!(mem_total, set_mem_total_text);
        push!(battery_frac, set_battery_frac);
        push!(battery_sub, set_battery_sub);
        push!(saver, set_saver_on);
        push!(charging, set_battery_charging);
        push!(mem_visible, set_mem_visible);
        push!(mem_pct, set_mem_pct_text);
        push!(mem_used, set_mem_used_text);
        push!(mem_frac, set_mem_frac);
        push!(has_media, set_has_media);
        push!(title, set_media_title);
        push!(artist, set_media_artist);
        push!(elapsed, set_media_elapsed);
        push!(lyric_a, set_lyric_a);
        push!(lyric_b, set_lyric_b);
        push!(lyric_c, set_lyric_c);
        push!(playing, set_playing);
        push!(progress, set_progress);
        push!(has_weather, set_has_weather);
        push!(weather_temp, set_weather_temp);
        push!(weather_sky, set_weather_sky);
        push!(weather_day, set_weather_day);
        push!(timer_active, set_timer_active);
        push!(timer_text, set_timer_text);
        push!(timer_frac, set_timer_frac);
        push!(focus_active, set_focus_active);
        push!(focus_until, set_focus_until);
        push!(pill_time, set_pill_time);
        push!(focus_frac, set_focus_frac);
        push!(notif_denied, set_notif_denied);
        push!(notif_peek, set_notif_peek);
        push!(peek_kind, set_peek_kind);
        push!(peek_title, set_peek_title);
        push!(peek_body, set_peek_body);
        push!(user_name, set_user_name);
        push!(user_initial, set_user_initial);
        push!(dnd, set_dnd);
        push!(quiet, set_quiet);
        push!(volume, set_volume);
        push!(muted, set_muted);
        push!(mic_present, set_mic_present);
        push!(mic_muted, set_mic_muted);
        push!(wifi_present, set_wifi_present);
        push!(wifi_on, set_wifi_on);
        push!(wifi_sub, set_wifi_sub);
        push!(wifi_bars, set_wifi_bars);
        push!(bt_present, set_bt_present);
        push!(bt_on, set_bt_on);
        push!(start_armed, set_start_armed);
        push!(timer_done, set_timer_done);
        if old.notif_peek != t.notif_peek || (t.notif_peek && old.peek_title != t.peek_title) {
            ui.set_peek_has_image(peek_image.is_some());
            if let Some(img) = &peek_image {
                ui.set_peek_image(img.clone());
            }
        }
        if new_art {
            ui.set_has_artwork(app.artwork.is_some());
            if let Some(img) = &app.artwork {
                ui.set_artwork(img.clone());
            }
            if let Some(img) = &app.artwork_soft {
                ui.set_artwork_soft(img.clone());
            }
            ui.set_glow(color(app.glow));
        }
    }
}

/// Stash, to-do, calendar and the account picture: rebuilt only on change.
/// Days in [from, to) that have at least one event.
fn event_days(events: &[ical::Event], from: chrono::NaiveDate, to: chrono::NaiveDate) -> HashSet<chrono::NaiveDate> {
    let t0 = from.and_time(chrono::NaiveTime::MIN);
    let t1 = to.and_time(chrono::NaiveTime::MIN);
    let mut out = HashSet::new();
    for o in ical::occurrences(events, t0, t1) {
        let last = if o.end > o.start { (o.end - chrono::Duration::seconds(1)).date() } else { o.start.date() };
        let mut d = o.start.date().max(from);
        while d <= last && d < to {
            out.insert(d);
            d += chrono::Duration::days(1);
        }
    }
    out
}

/// "In 30 min": the pill says an event is coming, once per event, and again
/// when it starts. Never in game mode or Do not disturb.
fn heads_up(app: &mut App, events: &[ical::Event]) {
    use chrono::Timelike;
    let lead = app.cfg.calendar.heads_up as i64;
    if lead == 0 || app.game || app.cfg.panel.do_not_disturb || app.focus.is_some() {
        return;
    }
    let now = chrono::Local::now().naive_local();
    let soon = now + chrono::Duration::minutes(lead);
    for o in ical::occurrences(events, now - chrono::Duration::minutes(1), soon + chrono::Duration::minutes(1)) {
        if o.all_day || o.start < now - chrono::Duration::minutes(1) {
            continue;
        }
        let mins = (o.start - now).num_minutes();
        // two moments: the heads-up (lead time) and the start itself
        let stage = if mins <= 0 { 2u8 } else if mins <= lead { 1 } else { continue };
        let key = (o.uid.clone(), o.start, stage);
        if app.heads_done.contains(&key) {
            continue;
        }
        // a heads-up after the start would be noise
        if stage == 1 && app.heads_done.contains(&(o.uid.clone(), o.start, 2)) {
            continue;
        }
        app.heads_done.insert(key);
        let when = if stage == 2 { "Starting now".to_string() } else { format!("In {} min · {:02}:{:02}", mins.max(1), o.start.hour(), o.start.minute()) };
        app.alert = Some(Alert { kind: 4, title: o.summary.clone(), body: when, image: None, until: Instant::now() + Duration::from_secs(10) });
        if stage == 2 {
            user::chime();
        }
        break;
    }
    // forget old events
    let cut = now - chrono::Duration::hours(12);
    app.heads_done.retain(|k| k.1 > cut);
}

/// "Up next": what is on now and the next seven days, at most 4.
fn set_agenda(app: &App, events: &[ical::Event]) {
    use chrono::{Datelike, Timelike};
    let now = chrono::Local::now().naive_local();
    let today = now.date();
    let end = (today + chrono::Duration::days(8)).and_time(chrono::NaiveTime::MIN);
    let item = |o: ical::Occurrence| {
            let on_now = o.start <= now && now < o.end;
            let hm = |t: chrono::NaiveDateTime| format!("{:02}:{:02}", t.hour(), t.minute());
            let day = |d: chrono::NaiveDate| {
                if d == today {
                    "Today".to_string()
                } else if d == today + chrono::Duration::days(1) {
                    "Tomorrow".to_string()
                } else {
                    let w = sysinfo::format_date(d.year(), d.month(), d.day(), "ddd");
                    let mut c = w.chars();
                    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
                }
            };
            let when = if on_now {
                if o.all_day { "Today".to_string() } else { format!("Now · {}", hm(o.end)) }
            } else if o.all_day {
                day(o.start.date())
            } else {
                format!("{} {}", day(o.start.date()), hm(o.start))
            };
            let local = o.uid.strip_prefix("local-").and_then(|n| n.parse().ok()).unwrap_or(-1);
            AgendaItem { when: when.into(), title: o.summary.into(), now: on_now, local }
    };
    let items: Vec<AgendaItem> = ical::occurrences(events, now, end)
        .into_iter()
        .filter(|o| !(o.all_day && o.end <= now))
        .take(4)
        .map(&item)
        .collect();
    let t0 = today.and_time(chrono::NaiveTime::MIN);
    let today_items: Vec<AgendaItem> = ical::occurrences(events, t0, t0 + chrono::Duration::days(1))
        .into_iter()
        .map(|o| {
            let past = o.end <= now && !o.all_day;
            let mut a = item(o.clone());
            // today's list says the time only
            if !a.now {
                a.when = if o.all_day { "All day".into() } else { format!("{:02}:{:02}", o.start.hour(), o.start.minute()).into() };
            }
            if past {
                a.when = format!("{} ✓", a.when).into();
            }
            a
        })
        .collect();
    let model = slint::ModelRc::new(slint::VecModel::from(items));
    let today_model = slint::ModelRc::new(slint::VecModel::from(today_items));
    let has = !app.cfg.calendar.links.is_empty();
    for b in &app.bars {
        b.ui.set_agenda(model.clone());
        b.ui.set_today_items(today_model.clone());
        b.ui.set_has_calendars(has);
    }
}

type Rgba8 = (u32, u32, Vec<u8>);

#[derive(Default)]
struct WpLib {
    rev: u64,
    current: Option<(std::path::PathBuf, Rgba8)>,
    list: Vec<(std::path::PathBuf, Option<Rgba8>)>,
}

/// Read the current wallpaper's thumbnail, and the picker's list too.
fn load_wallpapers(app: &App, with_list: bool) {
    let lib = app.wp_lib.clone();
    let extra = app.cfg.appearance.wallpapers.clone();
    std::thread::spawn(move || {
        let cur = wallpaper::current_thumbnail(160, 90);
        let list = with_list.then(|| {
            wallpaper::library(&extra)
                .into_iter()
                .map(|p| {
                    let t = wallpaper::thumbnail(&p, 240, 135);
                    (p, t)
                })
                .collect::<Vec<_>>()
        });
        let mut l = lib.lock().unwrap();
        l.current = cur;
        if let Some(list) = list {
            l.list = list;
        }
        l.rev += 1;
    });
}

fn pretty_file(p: &std::path::Path) -> String {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if stem.eq_ignore_ascii_case("TranscodedWallpaper") {
        return "Current wallpaper".into();
    }
    let parent = p.parent().and_then(|d| d.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let s = stem.replace(['_', '-'], " ");
    if parent.is_empty() { s } else { format!("{s} · {parent}") }
}

/// The wallpaper pill: thumbnails when they change, a picture you added.
fn tick_wallpaper_pill(app: &mut App) {
    let added = app.wp_added.lock().unwrap().take();
    if let Some(added) = added {
        if !app.cfg.appearance.wallpapers.contains(&added) {
            app.cfg.appearance.wallpapers.push(added.clone());
            save_config(app);
        }
        std::thread::spawn(move || {
            wallpaper::set(&added);
        });
        app.wp_next = Instant::now() + Duration::from_millis(800);
        load_wallpapers(app, true);
    }
    let rev = app.wp_lib.lock().unwrap().rev;
    if rev == app.wp_lib_rev {
        return;
    }
    app.wp_lib_rev = rev;
    let l = app.wp_lib.lock().unwrap();
    let cur_path = l.current.as_ref().map(|c| c.0.to_string_lossy().to_lowercase());
    let thumb = l.current.as_ref().map(|(_, (w, h, px))| rgba_image(*w, *h, px));
    let name = l.current.as_ref().map(|(p, _)| pretty_file(p)).unwrap_or_default();
    let items: Vec<WpItem> = l
        .list
        .iter()
        .map(|(p, t)| {
            let img = t.as_ref().map(|(w, h, px)| rgba_image(*w, *h, px));
            WpItem {
                has_thumb: img.is_some(),
                thumb: img.unwrap_or_default(),
                name: pretty_file(p).into(),
                current: cur_path.as_deref() == Some(p.to_string_lossy().to_lowercase().as_str()),
            }
        })
        .collect();
    let paths: Vec<std::path::PathBuf> = l.list.iter().map(|(p, _)| p.clone()).collect();
    drop(l);
    app.wp_paths = paths;
    let model = slint::ModelRc::new(slint::VecModel::from(items));
    for b in &app.bars {
        b.ui.set_has_wp_thumb(thumb.is_some());
        if let Some(t) = &thumb {
            b.ui.set_wp_thumb(t.clone());
        }
        b.ui.set_wp_name(name.clone().into());
        b.ui.set_wp_list(model.clone());
    }
}

/// Background: the apps' tray icons, rebuilt when the tray changed.
fn tick_tray(app: &mut App) {
    let rev = tray::rev();
    if rev == app.tray_rev {
        return;
    }
    app.tray_rev = rev;
    let (_, icons) = tray::snapshot();
    let mut keep = HashMap::new();
    let items: Vec<TrayItem> = icons
        .iter()
        .map(|i| {
            let key = (i.owner, i.uid, i.icon_rev);
            let img = app
                .tray_imgs
                .get(&key)
                .cloned()
                .or_else(|| i.icon.as_ref().map(|p| rgba_image(p.width, p.height, &p.rgba)));
            if let Some(im) = &img {
                keep.insert(key, im.clone());
            }
            TrayItem { tip: i.tip.clone().into(), has_icon: img.is_some(), icon: img.unwrap_or_default() }
        })
        .collect();
    app.tray_imgs = keep;
    app.tray_icons = icons;
    let model = slint::ModelRc::new(slint::VecModel::from(items));
    for b in &app.bars {
        b.ui.set_tray(model.clone());
    }
}

/// The memory card's app list: read only while a card is open.
fn tick_memory_card(app: &mut App) {
    let open = !app.game && app.bars.iter().any(|b| b.ui.get_mem_card() == 2);
    let (rev, top) = {
        let mut st = app.procmem.lock().unwrap();
        if st.active != open {
            st.active = open;
            st.skip = app.cfg.game_mode.exe_names.clone();
            if !open {
                st.top.clear();
                st.rev += 1;
            }
        }
        (st.rev, st.top.clone())
    };
    if rev == app.procmem_rev {
        return;
    }
    app.procmem_rev = rev;
    let sp = app.procmem.lock().unwrap().split;
    let gb = |b: u64| {
        let g = b as f64 / (1u64 << 30) as f64;
        if g >= 10.0 { format!("{g:.0} GB") } else { format!("{g:.1} GB") }
    };
    let t = sp.total.max(1) as f32;
    let split = MemSplit {
        known: open && sp.total > 0,
        in_use: sp.in_use as f32 / t,
        ready: sp.kept_ready as f32 / t,
        in_use_text: gb(sp.in_use).into(),
        ready_text: gb(sp.kept_ready).into(),
        free_text: gb(sp.free).into(),
        prog_text: gb(sp.programs).into(),
        win_text: gb(sp.in_use.saturating_sub(sp.programs)).into(),
        prog_frac: sp.programs as f32 / sp.in_use.max(1) as f32,
    };
    for b in &app.bars {
        b.ui.set_mem_split(split.clone());
    }
    let max = top.first().map(|a| a.bytes).unwrap_or(1).max(1) as f32;
    let items: Vec<MemApp> = top
        .iter()
        .take(5)
        .map(|a| {
            let icon = app
                .icons
                .entry(a.exe.to_lowercase())
                .or_insert_with(|| apps::icon_rgba(&a.exe).map(|i| rgba_image(i.width, i.height, &i.rgba)))
                .clone();
            let gb = a.bytes as f64 / (1u64 << 30) as f64;
            let size = if gb >= 1.0 { format!("{gb:.1} GB") } else { format!("{:.0} MB", a.bytes as f64 / (1u64 << 20) as f64) };
            MemApp { name: a.name.clone().into(), size: size.into(), frac: a.bytes as f32 / max, has_icon: icon.is_some(), icon: icon.unwrap_or_default() }
        })
        .collect();
    let model = slint::ModelRc::new(slint::VecModel::from(items));
    for b in &app.bars {
        b.ui.set_mem_top(model.clone());
    }
}

fn tick_lists(app: &mut App) {
    // stash
    let st = app.stash.state.lock().unwrap();
    if st.rev != app.stash_rev {
        app.stash_rev = st.rev;
        // A new screenshot or download: say so in the pill, like a notification.
        let newest = st.items.iter().map(|e| e.id).max().unwrap_or(0);
        if app.stash_primed && newest > app.stash_seen && app.cfg.panel.stash_alerts && !app.cfg.panel.do_not_disturb && app.focus.is_none() && !app.game {
            if let Some(e) = st.items.iter().find(|e| e.id == newest) {
                let what = match e.kind {
                    stash::Kind::Image if e.sub == "Screenshot" => Some("Screenshot saved"),
                    stash::Kind::File if e.sub != "Copied" => Some("Download finished"),
                    _ => None,
                };
                if let Some(what) = what {
                    let image = e.thumb.as_ref().map(|t| rgba_image(t.width, t.height, &t.rgba));
                    app.alert = Some(Alert { kind: 1, title: what.into(), body: format!("{} · in your Stash", e.title), image, until: Instant::now() + alert_for(&app.cfg) });
                }
            }
        }
        app.stash_seen = app.stash_seen.max(newest);
        app.stash_primed = true;
        let mut items = Vec::new();
        let mut ids = Vec::new();
        let mut keep = HashSet::new();
        for e in &st.items {
            keep.insert(e.id);
            let img = match (app.stash_imgs.get(&e.id), &e.thumb) {
                (Some(i), _) => Some(i.clone()),
                (None, Some(t)) => {
                    let i = rgba_image(t.width, t.height, &t.rgba);
                    app.stash_imgs.insert(e.id, i.clone());
                    Some(i)
                }
                _ => None,
            };
            let kind = match e.kind {
                stash::Kind::Text => 0,
                stash::Kind::Image => 1,
                stash::Kind::File => 2,
                stash::Kind::Note => 3,
                stash::Kind::Code => 4,
            };
            let size = e.path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len());
            let sub = match (size, e.kind) {
                (Some(n), stash::Kind::File | stash::Kind::Image) => format!("{} · {}", human_size(n), e.sub),
                _ => e.sub.clone(),
            };
            items.push(StashItem {
                kind,
                title: e.title.clone().into(),
                sub: sub.into(),
                has_image: img.is_some(),
                image: img.unwrap_or_default(),
            });
            ids.push((e.id, e.kind, e.title.clone()));
        }
        drop(st);
        app.stash_imgs.retain(|id, _| keep.contains(id));
        app.stash_ids = ids;
        for b in &app.bars {
            b.ui.set_stash(slint::ModelRc::new(slint::VecModel::from(items.clone())));
        }
    } else {
        drop(st);
    }

    // to-do
    if app.todos_dirty {
        app.todos_dirty = false;
        save_todos(&app.todos);
        let items: Vec<TodoItem> = app.todos.iter().map(|t| TodoItem { text: t.text.clone().into(), done: t.done }).collect();
        let left = app.todos.iter().filter(|t| !t.done).count() as i32;
        for b in &app.bars {
            b.ui.set_todos(slint::ModelRc::new(slint::VecModel::from(items.clone())));
            b.ui.set_todo_left(left);
        }
    }

    // calendar (Monday first)
    use chrono::Datelike;
    let today = chrono::Local::now().date_naive();
    let key = (today.year(), today.month(), today.day(), app.cal_offset);
    let minute = chrono::Local::now().naive_local().and_utc().timestamp() / 60;
    let cal_rev = app.calendar.lock().unwrap().rev.wrapping_add(app.my_rev << 32);
    let sunday = app.cfg.calendar.sunday_first;
    let need = (cal_rev, minute) != app.agenda_key || key != app.cal_key || cal_rev != app.cal_rev || sunday != app.cal_sunday;
    let mut events = if need { app.calendar.lock().unwrap().events.clone() } else { Vec::new() };
    if need {
        events.extend(app.my_events.iter().map(|e| ical::Event::single(&format!("local-{}", e.id), &e.title, e.start, e.end, e.all_day)));
    }
    if (cal_rev, minute) != app.agenda_key {
        app.agenda_key = (cal_rev, minute);
        set_agenda(app, &events);
        heads_up(app, &events);
    }
    if key != app.cal_key || cal_rev != app.cal_rev || sunday != app.cal_sunday {
        app.cal_sunday = sunday;
        app.cal_rev = cal_rev;
        app.cal_key = key;
        let months = today.year() * 12 + today.month0() as i32 + app.cal_offset;
        let (y, m) = (months.div_euclid(12), months.rem_euclid(12) as u32 + 1);
        if let Some(first) = chrono::NaiveDate::from_ymd_opt(y, m, 1) {
            let from_start = |d: chrono::NaiveDate| if sunday { d.weekday().num_days_from_sunday() } else { d.weekday().num_days_from_monday() } as i64;
            let lead = from_start(first);
            let next = if m == 12 { chrono::NaiveDate::from_ymd_opt(y + 1, 1, 1) } else { chrono::NaiveDate::from_ymd_opt(y, m + 1, 1) };
            let len = next.map(|n| (n - first).num_days()).unwrap_or(30);
            let cells = ((lead + len + 6) / 7) * 7;
            let grid0 = first - chrono::Duration::days(lead);
            let busy = event_days(&events, grid0, grid0 + chrono::Duration::days(cells));
            let days: Vec<CalDay> = (0..cells)
                .map(|i| {
                    let d = first + chrono::Duration::days(i - lead);
                    CalDay { day: d.day() as i32, in_month: d.month() == m, today: d == today, has_event: busy.contains(&d) }
                })
                .collect();
            let mut title = sysinfo::format_date(y, m, 1, "MMMM yyyy");
            if let Some(c) = title.chars().next() {
                title = c.to_uppercase().collect::<String>() + &title[c.len_utf8()..];
            }
            let weekdays: Vec<SharedString> = (0..7)
                .map(|i| {
                    // 2024-01-01 was a Monday, 2023-12-31 a Sunday
                    let d = chrono::NaiveDate::from_ymd_opt(2024, 1, 1).unwrap() + chrono::Duration::days(i as i64 - if sunday { 1 } else { 0 });
                    let w = sysinfo::format_date(d.year(), d.month(), d.day(), "ddd");
                    w.chars().next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default().into()
                })
                .collect();
            // this week, for the calendar tile
            let monday = today - chrono::Duration::days(from_start(today));
            let week_busy = event_days(&events, monday, monday + chrono::Duration::days(7));
            let week: Vec<CalDay> = (0..7)
                .map(|i| {
                    let d = monday + chrono::Duration::days(i);
                    CalDay { day: d.day() as i32, in_month: true, today: d == today, has_event: week_busy.contains(&d) }
                })
                .collect();
            let mut today_text = sysinfo::format_date(today.year(), today.month(), today.day(), "dddd d MMMM");
            if let Some(c) = today_text.chars().next() {
                today_text = c.to_uppercase().collect::<String>() + &today_text[c.len_utf8()..];
            }
            let short: Vec<SharedString> = (0..7)
                .map(|i| {
                    let d = monday + chrono::Duration::days(i);
                    sysinfo::format_date(d.year(), d.month(), d.day(), "ddd").into()
                })
                .collect();
            for b in &app.bars {
                b.ui.set_cal_weekdays_short(slint::ModelRc::new(slint::VecModel::from(short.clone())));
                b.ui.set_week_days(slint::ModelRc::new(slint::VecModel::from(week.clone())));
                b.ui.set_today_text(today_text.clone().into());
                b.ui.set_cal_title(title.clone().into());
                b.ui.set_cal_days(slint::ModelRc::new(slint::VecModel::from(days.clone())));
                {
                    b.ui.set_cal_weekdays(slint::ModelRc::new(slint::VecModel::from(weekdays.clone())));
                }
            }
        }
    }

    // account picture, once known
    if !app.picture_shown {
        if let Some((w, h, rgba)) = app.picture.lock().unwrap().as_ref() {
            let img = rgba_image(*w, *h, rgba);
            for b in &app.bars {
                b.ui.set_user_picture(img.clone());
                b.ui.set_has_user_picture(true);
            }
            app.picture_shown = true;
        }
    }
}

/// The plan usage pill: the numbers Claude Code last reported, or made-up
/// ones marked "Sample data" until it is connected.
fn tick_usage(app: &mut App) {
    use chrono::{Datelike, Timelike};
    use orion_core::usage;
    let on = app.cfg.widgets.claude_usage;
    let now = chrono::Local::now();
    let real = if app.cfg.widgets.sample { None } else { orion_platform::claude_usage::load() };
    let sample = real.is_none();
    let minute = now.timestamp() / 60;
    let at = real.as_ref().map(|r| r.0.at).unwrap_or(0);
    let key = (on, sample, at, minute);
    if app.usage_key == Some(key) {
        return;
    }
    app.usage_key = Some(key);
    let day_label = |d: chrono::NaiveDate| {
        let w = sysinfo::format_date(d.year(), d.month(), d.day(), "ddd");
        w.chars().next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default()
    };
    let when = |t: chrono::DateTime<chrono::Local>| format!("{} {}:{:02}", sysinfo::format_date(t.year(), t.month(), t.day(), "ddd"), t.hour(), t.minute());
    let (session, week, s_left, w_reset, model, per_day, pace, days) = if let Some((u, d)) = real {
        let v = usage::view(&u, &d, now.timestamp());
        let today = now.date_naive();
        let top = v.bars.iter().flatten().fold(1.0f32, |a, b| a.max(*b));
        let days: Vec<UsageDay> = (0..7)
            .map(|i| {
                let date = v.start + chrono::Duration::days(i);
                let b = v.bars[i as usize];
                UsageDay { label: day_label(date).into(), num: date.day() as i32, v: b.unwrap_or(0.0) / top, future: b.is_none(), today: date == today }
            })
            .collect();
        (
            v.session,
            v.week,
            v.session_left,
            v.week_reset.map(when).unwrap_or_default(),
            u.model,
            if v.per_day > 0.0 { format!("~{:.0}% a day to reset", v.per_day) } else { String::new() },
            if v.week > 0.0 { format!("At this pace it ends at about {:.0}%.", v.pace_end.min(100.0)) } else { String::new() },
            days,
        )
    } else {
        // made-up figures, shown as such
        let today = now.date_naive();
        let start = today - chrono::Duration::days(4);
        let vals = [0.45f32, 0.3, 0.62, 0.85, 0.55];
        let days: Vec<UsageDay> = (0..7)
            .map(|i| {
                let date = start + chrono::Duration::days(i);
                UsageDay { label: day_label(date).into(), num: date.day() as i32, v: vals.get(i as usize).copied().unwrap_or(0.0), future: i > 4, today: i == 4 }
            })
            .collect();
        let reset = (now + chrono::Duration::days(3)).with_hour(2).and_then(|t| t.with_minute(46)).unwrap_or(now);
        (34.0, 58.0, "2h 14m".to_string(), when(reset), "Opus".to_string(), "~19% a day to reset".to_string(), "At this pace it ends at about 85%.".to_string(), days)
    };
    for b in &app.bars {
        b.ui.set_usage_visible(on && !app.game);
        b.ui.set_u_sample(sample);
        b.ui.set_u_session(session);
        b.ui.set_u_week(week);
        b.ui.set_u_session_left(s_left.clone().into());
        b.ui.set_u_week_reset(w_reset.clone().into());
        b.ui.set_u_model(model.clone().into());
        b.ui.set_u_per_day(per_day.clone().into());
        b.ui.set_u_pace(pace.clone().into());
        b.ui.set_u_days(slint::ModelRc::new(slint::VecModel::from(days.clone())));
    }
}

fn helper_status() -> &'static str {
    if helper::connected() {
        "Running. Admin apps work like any other."
    } else if helper::is_installed() {
        "Installed, starting… If it stays like this, click Reinstall."
    } else {
        "Not installed yet. Click Reinstall and say Yes to Windows."
    }
}

/// Show the updater's progress in the settings, and say once when a new
/// version is ready.
fn tick_update(app: &mut App) {
    if let Some(s) = app.settings.as_ref() {
        let st = helper_status();
        if s.get_helper_status().as_str() != st {
            s.set_helper_status(st.into());
        }
    }
    app.upd_auto.store(app.cfg.shell.auto_update, std::sync::atomic::Ordering::SeqCst);
    let now = app.upd.lock().unwrap().clone();
    if now == app.upd_seen {
        return;
    }
    if let Some(s) = app.settings.as_ref() {
        s.set_update_status(now.status.clone().into());
        s.set_update_ready(now.ready.is_some());
        s.set_update_busy(now.busy);
    }
    if let (Some(v), None) = (&now.ready, &app.upd_seen.ready) {
        if !app.game && !app.cfg.panel.do_not_disturb {
            app.alert = Some(Alert { kind: 1, title: format!("Orion {v} is ready"), body: "Right-click the pill and choose Restart to update.".into(), image: None, until: Instant::now() + alert_for(&app.cfg) });
        }
    }
    app.upd_seen = now;
}

fn tick_slow(shared: &Shared) {
    // proof of life for the guard, and the cost log (before anything can bail out)
    orion_platform::state::beat();
    perf::tick();
    // Window-procedure events first (no borrow needed).
    let explorer_restarted = shell::take(&shell::TASKBAR_CREATED);
    if shell::take(&shell::DISPLAY_CHANGED) {
        tracing::info!("display changed");
        sync_monitors(shared);
    }
    let wallpaper_changed = shell::take(&shell::WALLPAPER_CHANGED);
    let Ok(mut app) = shared.try_borrow_mut() else { return };
    let app = &mut *app;

    reload_config_if_changed(app);
    update_game_mode(app);
    tick_usage(app);
    tick_update(app);
    if app.cfg.shell.tray_icons != tray::running() {
        if app.cfg.shell.tray_icons {
            tray::start();
        } else {
            tray::stop();
        }
    }
    tray::keep_first();
    // the volume keys are ours only while not in a game
    mediakeys::set_enabled(app.cfg.shell.hide_volume_osd && !app.game);
    update_winkey(app);
    let want_light = match app.cfg.appearance.theme.as_str() {
        "light" => true,
        "auto" => user::apps_use_light(),
        _ => false,
    };
    if !app.theme_built || want_light != app.light {
        app.theme_built = true;
        rebuild_theme(app);
    }
    apply_size(app);
    apply_glass(app);
    if app.game {
        return;
    }
    if explorer_restarted && app.cfg.shell.hide_taskbar {
        tracing::info!("explorer restarted; hiding its new taskbar");
        taskbar::hide();
    }
    taskbar::enforce_hidden(); // no-op unless hiding; only touches what changed
    for bar in &app.bars {
        if let Some(h) = bar.hwnd {
            let (x, y, w, hh) = bar.rect;
            overlay::enforce(h, x, y, w, hh);
        }
    }
    update_launch(app);
    refresh_apps(app);
    if wallpaper_changed {
        app.wp_next = Instant::now();
    }
    update_wallpaper(app);
}

/// Pick up edits made in Notepad ("Orion settings").
fn reload_config_if_changed(app: &mut App) {
    let path = config::config_path();
    let m = mtime(&path);
    if m == app.cfg_mtime {
        return;
    }
    app.cfg_mtime = m;
    let Ok(s) = std::fs::read_to_string(&path) else { return };
    let new = match Config::parse(&s) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("config has an error, keeping the old one: {e}");
            return;
        }
    };
    tracing::info!("config reloaded");
    if let Some(s) = app.settings.as_ref() {
        if s.window().is_visible() {
            settings::refresh(s, &new);
        }
    }
    apply_new_config(app, new);
}

/// Apply a changed config (from the file or the settings window).
fn apply_new_config(app: &mut App, new: Config) {
    if new.shell.hide_taskbar != app.cfg.shell.hide_taskbar {
        if new.shell.hide_taskbar {
            taskbar::hide();
        } else {
            taskbar::restore();
        }
    }
    {
        let mut w = app.weather.lock().unwrap();
        w.town = new.weather.town.clone();
        w.fahrenheit = new.weather.units == "fahrenheit";
    }
    if new.appearance.name != app.cfg.appearance.name {
        let n = app.name.clone();
        let fixed = new.appearance.name.trim().to_string();
        std::thread::spawn(move || {
            let v = if fixed.is_empty() { user::first_name() } else { fixed };
            *n.lock().unwrap() = Some(v);
        });
    }
    // Only a colour change re-reads the wallpaper (slow); other appearance
    // settings (clock, spacing, ...) just update the bars.
    let recolour = new.appearance.wallpaper_colors != app.cfg.appearance.wallpaper_colors || new.appearance.accent != app.cfg.appearance.accent;
    let retint = new.appearance.theme != app.cfg.appearance.theme || new.appearance.tint != app.cfg.appearance.tint
        || new.appearance.frosted != app.cfg.appearance.frosted;
    let recolour = recolour || new.appearance.island_color != app.cfg.appearance.island_color;
    let new_walls = new.appearance.wallpapers != app.cfg.appearance.wallpapers;
    if new.apps != app.cfg.apps {
        app.apps_key.clear();
    }
    let reserve_changed = (new.shell.reserve_top && !new.shell.auto_hide) != (app.cfg.shell.reserve_top && !app.cfg.shell.auto_hide)
        || new.shell.dock_bottom != app.cfg.shell.dock_bottom;
    if new.calendar != app.cfg.calendar {
        app.calendar.lock().unwrap().links = new.calendar.links.clone();
        app.agenda_key.0 = u64::MAX;
    }
    app.cfg = new;
    for b in &app.bars {
        apply_config_to_ui(&b.ui, &app.cfg);
        b.ui.set_orion_start(app.cfg.shell.orion_start);
    }
    if reserve_changed {
        let (reserve, game) = (app.cfg.shell.reserve_top && !app.cfg.shell.auto_hide, app.game);
        let dock = app.cfg.shell.dock_bottom;
        for bar in &mut app.bars {
            prepare_bar(bar, reserve, game, dock);
        }
    }
    update_winkey(app);
    if recolour {
        app.wp_key.clear();
        app.wp_next = Instant::now();
    } else if new_walls {
        load_wallpapers(app, false);
    }
    if recolour || retint {
        rebuild_theme(app);
    }
    apply_size(app);
    apply_glass(app);
}

fn update_game_mode(app: &mut App) {
    let gm = &app.cfg.game_mode;
    let mut in_game = false;
    if gm.enabled {
        let fg = game::foreground_exe_name();
        let listed = fg.as_deref().is_some_and(|n| gm.exe_names.iter().any(|e| e == n));
        let own = fg.as_deref().is_some_and(|n| n == "orion.exe");
        in_game = listed || (!own && game::fullscreen_busy());
    }
    // Two readings to enter, three to leave: no flapping on brief states.
    if in_game != app.game {
        app.game_ticks += 1;
        let needed = if in_game { 2 } else { 3 };
        if app.game_ticks < needed {
            return;
        }
    }
    app.game_ticks = 0;
    if in_game == app.game {
        return;
    }
    app.game = in_game;
    tracing::info!("game mode {}", if in_game { "on" } else { "off" });
    for b in &app.bars {
        if in_game {
            b.ui.set_pill_open(false);
            b.ui.invoke_close_menu();
            b.ui.set_qs_open(false);
            b.ui.invoke_hide_wins();
            b.ui.set_mem_card(0);
            b.ui.set_wp_card(0);
            if b.ui.get_start_open() {
                b.ui.invoke_close_start();
            }
        }
        if let Some(h) = b.hwnd {
            overlay::set_visible(h, !in_game);
        }
    }
}

fn file_name_lower(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase()
}

fn pretty_name(exe: &str, title: &str) -> String {
    let stem = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    let stem = stem.strip_suffix(".exe").or_else(|| stem.strip_suffix(".EXE")).unwrap_or(stem);
    if stem.is_empty() {
        return title.to_string();
    }
    let mut c = stem.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn usage_path() -> std::path::PathBuf {
    orion_platform::state::data_dir().join("apps-usage.json")
}

fn refresh_apps(app: &mut App) {
    let wins: Vec<OpenApp> = apps::list_windows();
    let fg = game::foreground_exe_name();
    // (entry, name, icon from the shortcut)
    let mut entries: Vec<(Entry, String, Option<Image>)> = Vec::new();
    let windows_of = |exe: &str| -> Vec<RawHwnd> { wins.iter().filter(|o| o.exe.eq_ignore_ascii_case(exe)).map(|o| o.hwnd).collect() };
    if app.cfg.apps.from_taskbar {
        for (exe, name, lnk, icon) in &app.taskbar_pins {
            let e = Entry { exe: exe.clone(), hwnds: windows_of(exe), pinned: true, target: Some(lnk.clone()) };
            entries.push((e, name.clone(), icon.clone()));
        }
    }
    for p in &app.cfg.apps.pinned {
        if entries.iter().any(|(e, _, _)| e.exe.eq_ignore_ascii_case(p)) {
            continue;
        }
        entries.push((Entry { exe: p.clone(), hwnds: windows_of(p), pinned: true, target: None }, pretty_name(p, ""), None));
    }
    for o in &wins {
        if !entries.iter().any(|(e, _, _)| e.exe.eq_ignore_ascii_case(&o.exe)) {
            let name = pretty_name(&o.exe, &o.title);
            entries.push((Entry { exe: o.exe.clone(), hwnds: windows_of(&o.exe), pinned: false, target: None }, name, None));
        }
    }
    // launchers and the like that the user keeps off the bar
    if !app.cfg.apps.hidden.is_empty() {
        let hidden = &app.cfg.apps.hidden;
        entries.retain(|(e, _, _)| !hidden.iter().any(|h| h.eq_ignore_ascii_case(&file_name_lower(&e.exe))));
    }
    // Remember who is in front (how often, how lately), then give the slots
    // to open apps first, then pinned ones, the most used first. The rest go
    // behind the "…". Whoever makes the cut keeps their usual place.
    if let Some(f) = fg.as_deref() {
        if let Some((e, _, _)) = entries.iter().find(|(e, _, _)| file_name_lower(&e.exe) == f) {
            if app.usage.bump(&e.exe) {
                app.usage_dirty = true;
            }
        }
    }
    if app.usage_dirty && app.usage_saved.elapsed() > Duration::from_secs(30) {
        app.usage.save(&usage_path());
        app.usage_dirty = false;
        app.usage_saved = Instant::now();
    }
    let max = app.cfg.apps.max_shown as usize;
    let cands: Vec<orion_core::appsrank::Cand> =
        entries.iter().map(|(e, _, _)| app.usage.cand(&e.exe, !e.hwnds.is_empty(), e.pinned)).collect();
    let (shown, over) = orion_core::appsrank::split(&cands, max);
    let mut slots: Vec<Option<(Entry, String, Option<Image>)>> = entries.into_iter().map(Some).collect();
    let overflow: Vec<(Entry, String, Option<Image>)> = over.iter().filter_map(|&i| slots[i].take()).collect();
    let mut entries: Vec<(Entry, String, Option<Image>)> = shown.iter().filter_map(|&i| slots[i].take()).collect();
    let more_key = if overflow.is_empty() {
        None
    } else {
        let names: Vec<String> = overflow.iter().map(|(e, _, _)| format!("{}:{}", e.exe, e.hwnds.len())).collect();
        Some((format!("\u{2026}{}", names.join("|")), overflow.len(), false))
    };
    let mut key: Vec<(String, usize, bool)> = entries
        .iter()
        .map(|(e, _, _)| (e.exe.clone(), e.hwnds.len(), fg.as_deref() == Some(file_name_lower(&e.exe).as_str())))
        .collect();
    let n_shown = key.len();
    key.extend(more_key);
    if key == app.apps_key {
        // Window handles can change without the key changing.
        for ((e, _, _), old) in entries.into_iter().zip(app.entries.iter_mut()) {
            old.hwnds = e.hwnds;
        }
        app.overflow = overflow;
        if app.launching.is_some() {
            show_launching(app);
        }
        return;
    }
    let mut items: Vec<AppItem> = key
        .iter()
        .zip(&entries)
        .map(|((exe, n, active), (_, name, lnk_icon))| {
            let icon = lnk_icon.clone().or_else(|| {
                app.icons
                    .entry(exe.to_lowercase())
                    .or_insert_with(|| apps::icon_rgba(exe).map(|i| rgba_image(i.width, i.height, &i.rgba)))
                    .clone()
            });
            AppItem {
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
                title: SharedString::from(name.as_str()),
                running: *n > 0,
                active: *active,
                windows: *n as i32,
                more: false,
            }
        })
        .collect();
    let mut entries = entries;
    if key.len() > n_shown {
        items.push(AppItem { more: true, title: SharedString::from("More apps"), ..Default::default() });
    }
    app.apps_key = key;
    app.entries = entries.drain(..).map(|(e, _, _)| e).collect();
    if app.entries.len() < items.len() {
        // the "…" has no app behind it; keeps the indices lined up
        app.entries.push(Entry { exe: String::new(), hwnds: Vec::new(), pinned: false, target: None });
    }
    app.overflow = overflow;
    show_launching(app);
    app.apps_model = items.clone();
    for bar in &app.bars {
        bar.ui.set_apps(slint::ModelRc::new(slint::VecModel::from(items.clone())));
    }
}

/// Point the bars at the app that is starting (its icon hops), and stop once
/// it has a window or after a while.
fn show_launching(app: &mut App) {
    let i = match &app.launching {
        Some((exe, t)) if t.elapsed() < Duration::from_secs(10) => {
            match app.entries.iter().position(|e| e.exe.eq_ignore_ascii_case(exe)) {
                Some(i) if app.entries[i].hwnds.is_empty() => i as i32,
                _ => -1,
            }
        }
        _ => -1,
    };
    if i < 0 {
        app.launching = None;
    }
    for bar in &app.bars {
        if bar.ui.get_launching_i() != i {
            bar.ui.set_launching_i(i);
        }
    }
}

fn open_entry(e: &Entry) {
    match &e.target {
        Some(t) => user::open(t, None),
        None => launch(&e.exe),
    }
}

// ---------------------------------------------------------------- window peek

/// Fill the window peek of bar `idx` with the windows of app `i`.
fn fill_peek(app: &mut App, idx: usize, ui: &BarWindow, i: usize) {
    let Some(e) = app.entries.get(i) else { return };
    let exe = e.exe.clone();
    let wins: Vec<(RawHwnd, bool)> = apps::list_windows()
        .into_iter()
        .filter(|o| o.exe.eq_ignore_ascii_case(&exe))
        .map(|o| (o.hwnd, o.minimized))
        .collect();
    if let Some(bar) = app.bars.get_mut(idx) {
        bar.peek = wins;
    }
    set_peek_model(app, idx, ui, i);
}

fn set_peek_model(app: &mut App, idx: usize, ui: &BarWindow, i: usize) {
    let Some(bar) = app.bars.get(idx) else { return };
    let icon = app.apps_model.get(i).filter(|a| a.has_icon).map(|a| a.icon.clone());
    let titles: HashMap<RawHwnd, String> = apps::list_windows().into_iter().map(|o| (o.hwnd, o.title)).collect();
    let items: Vec<WinItem> = bar
        .peek
        .iter()
        .map(|&(h, minimized)| WinItem {
            title: titles.get(&h).cloned().unwrap_or_default().into(),
            has_icon: icon.is_some(),
            icon: icon.clone().unwrap_or_default(),
            minimized,
        })
        .collect();
    ui.set_wins(slint::ModelRc::new(slint::VecModel::from(items)));
}

// ---------------------------------------------------------------- Alt+Tab

/// Keys from the hook: open the switcher, move the selection, pick.
fn tick_switcher(app: &mut App) {
    let mut keys = winkey::take_switch();
    keys.extend(helper::take_switch());
    // Safety nets: Alt already up (its release was missed), or something
    // else was opened (Start, the pill, a menu): pick and let go.
    if keys.is_empty() {
        for i in 0..app.bars.len() {
            let b = &app.bars[i];
            if !b.ui.get_switch_open() {
                continue;
            }
            let other = b.ui.get_start_open() || b.ui.get_pill_open() || b.ui.get_menu_open() || b.ui.get_qs_open();
            let settled = b.switch_at.is_some_and(|t| t.elapsed() > Duration::from_millis(150));
            if other {
                switch_close(app, i);
            } else if settled && !winkey::alt_held() && !helper::alt_held() {
                switch_commit(app, i);
            }
        }
        return;
    }
    if app.game || app.bars.is_empty() {
        return;
    }
    let i = app.bars.iter().position(|b| b.ui.get_switch_open()).unwrap_or_else(|| {
        let (cx, cy) = user::cursor();
        app.bars.iter().position(|b| cx >= b.mon.x && cx < b.mon.x + b.mon.w && cy >= b.mon.y && cy < b.mon.y + b.mon.h).unwrap_or(0)
    });
    for k in keys {
        let open = app.bars[i].ui.get_switch_open();
        let n = app.bars[i].switch.len() as i32;
        let cols = app.bars[i].ui.get_switch_cols().max(1);
        let sel = app.bars[i].ui.get_switch_sel();
        let set = |app: &App, v: i32| app.bars[i].ui.set_switch_sel(v);
        use winkey::SwitchKey as K;
        match k {
            K::Next | K::Prev if !open => open_switcher(app, i, k == K::Next),
            _ if !open => {}
            K::Next if n > 0 => set(app, (sel + 1) % n),
            K::Prev if n > 0 => set(app, (sel + n - 1) % n),
            K::Up if sel >= cols => set(app, sel - cols),
            K::Down if sel + cols < n => set(app, sel + cols),
            K::Jump(d) => {
                if (d as i32) <= n {
                    set(app, d as i32 - 1);
                    switch_commit(app, i);
                } else {
                    switch_close(app, i);
                }
            }
            K::Close => switch_close_win(app, i, sel),
            K::Cancel => switch_close(app, i),
            K::Commit => switch_commit(app, i),
            _ => {}
        }
    }
}

fn open_switcher(app: &mut App, i: usize, forward: bool) {
    let list = apps::list_windows();
    for b in &app.bars {
        b.ui.invoke_close_menu();
        b.ui.set_pill_open(false);
        b.ui.set_qs_open(false);
        b.ui.invoke_hide_wins();
        if b.ui.get_start_open() {
            b.ui.invoke_close_start();
        }
    }
    let n = list.len() as i32;
    app.bars[i].switch = list.iter().map(|w| w.hwnd).collect();
    let items: Vec<SwitchItem> = list
        .iter()
        .map(|w| {
            let key = w.exe.to_lowercase();
            let icon = app.icons.entry(key.clone()).or_insert_with(|| apps::icon_rgba(&w.exe).map(|i| rgba_image(i.width, i.height, &i.rgba))).clone();
            let name = app.exe_names.entry(key).or_insert_with(|| procmem::describe(&w.exe)).clone();
            let sub = if w.minimized { format!("{name} · minimised") } else { name };
            SwitchItem { title: w.title.clone().into(), sub: sub.into(), has_icon: icon.is_some(), icon: icon.unwrap_or_default() }
        })
        .collect();
    let ui = &app.bars[i].ui;
    ui.set_switch_items(slint::ModelRc::new(slint::VecModel::from(items)));
    ui.set_switch_sel(if n <= 1 { 0 } else if forward { 1 } else { n - 1 });
    ui.set_switch_open(true);
    app.bars[i].switch_at = Some(Instant::now());
}

fn switch_close(app: &mut App, i: usize) {
    app.bars[i].ui.set_switch_open(false);
    app.bars[i].switch.clear();
}

fn switch_commit(app: &mut App, i: usize) {
    let sel = app.bars[i].ui.get_switch_sel().max(0) as usize;
    if let Some(&h) = app.bars[i].switch.get(sel) {
        apps::activate(h);
    }
    switch_close(app, i);
}

fn switch_close_win(app: &mut App, i: usize, k: i32) {
    let b = &mut app.bars[i];
    let k = k.max(0) as usize;
    if k >= b.switch.len() {
        return;
    }
    user::close_window(b.switch.remove(k));
    let items = b.ui.get_switch_items();
    let mut v: Vec<SwitchItem> = items.iter().collect();
    if k < v.len() {
        v.remove(k);
    }
    let n = v.len() as i32;
    b.ui.set_switch_items(slint::ModelRc::new(slint::VecModel::from(v)));
    b.ui.set_switch_sel(b.ui.get_switch_sel().min(n - 1).max(0));
}

/// Live previews in the peek's cards, once the peek has settled; or in the
/// Alt+Tab cards while that is up.
fn sync_thumbs(bar: &mut Bar) {
    let Some(dest) = bar.hwnd else { return };
    let ui = &bar.ui;
    if !ui.get_switch_open() {
        bar.switch_at = None;
    }
    if ui.get_switch_open() && !bar.switch.is_empty() {
        // let the card open first; the previews sit on top of it
        if bar.switch_at.is_some_and(|t| t.elapsed() < Duration::from_millis(220)) {
            bar.thumbs.sync(dest, &[]);
            return;
        }
        let (x0, y0) = (ui.get_switch_x_t(), ui.get_switch_y_t());
        let win_h = bar.rect.3 as f32 / bar.scale;
        // docked: the card sits mirrored in the window, its contents upright
        let dock_dy = if bar.docked { win_h - (y0 + ui.get_switch_h()) - y0 } else { 0.0 };
        let cols = ui.get_switch_cols().max(1) as usize;
        let (cw, th, gap, pad) = (ui.get_sw_card(), ui.get_sw_thumb(), ui.get_sw_gap(), ui.get_sw_pad());
        let ch = th + 46.0;
        let s = bar.scale;
        let wanted: Vec<(RawHwnd, (i32, i32, i32, i32))> = bar
            .switch
            .iter()
            .enumerate()
            .take(cols * 3)
            .map(|(k, &h)| {
                let (c, r) = ((k % cols) as f32, (k / cols) as f32);
                let x = x0 + pad + c * (cw + gap) + 6.0;
                // a strip at the top of each card stays clear for the number
                // and the close button (the live preview always draws on top)
                let y = y0 + pad + r * (ch + gap) + 30.0 + dock_dy;
                let (w, hh) = (cw - 12.0, th - 36.0);
                (h, ((x * s).round() as i32, (y * s).round() as i32, (w * s).round() as i32, (hh * s).round() as i32))
            })
            .collect();
        bar.thumbs.sync(dest, &wanted);
        return;
    }
    if !(ui.get_wins_open() && ui.get_wins_ready()) || bar.peek.is_empty() {
        bar.thumbs.sync(dest, &[]);
        return;
    }
    let (x0, y0) = (ui.get_wins_x_t(), ui.get_wins_y_t());
    let win_h = bar.rect.3 as f32 / bar.scale;
    let dock_dy = if bar.docked { win_h - (y0 + ui.get_wins_h_t()) - y0 } else { 0.0 };
    let cols = ui.get_wins_cols().max(1) as usize;
    let s = bar.scale;
    let wanted: Vec<(RawHwnd, (i32, i32, i32, i32))> = bar
        .peek
        .iter()
        .enumerate()
        .map(|(k, &(h, _))| {
            let (c, r) = ((k % cols) as f32, (k / cols) as f32);
            let x = x0 + WINS_PAD + c * (CARD_W + CARD_GAP) + 4.0 + 6.0;
            let y = y0 + WINS_PAD + r * (CARD_TITLE + THUMB_H + CARD_GAP) + CARD_TITLE + 6.0 + dock_dy;
            let (w, hh) = (CARD_W - 8.0 - 12.0, THUMB_H - 4.0 - 12.0);
            (h, ((x * s).round() as i32, (y * s).round() as i32, (w * s).round() as i32, (hh * s).round() as i32))
        })
        .collect();
    bar.thumbs.sync(dest, &wanted);
}

// ---------------------------------------------------------------- quick settings

fn qs_action(app: &mut App, ui: &BarWindow, a: &str) {
    let st = app.qs.state.lock().unwrap().clone();
    let mut close = false;
    match a {
        "dnd" => {
            app.cfg.panel.do_not_disturb = !app.cfg.panel.do_not_disturb;
            save_config(app);
        }
        // Orion's settings (the config file until the settings window exists)
        "settings" => {
            settings::open(app, -1);
            close = true;
        }
        "account" => {
            user::open("ms-settings:yourinfo", None);
            close = true;
        }
        "wifi" => app.qs.send(QsCommand::SetWifi(!st.wifi_on)),
        "bt" => app.qs.send(QsCommand::SetBluetooth(!st.bt_on)),
        "wifi-more" => {
            user::open("ms-settings:network-wifi", None);
            close = true;
        }
        "bt-more" => {
            user::open("ms-settings:bluetooth", None);
            close = true;
        }
        "mute" => app.qs.send(QsCommand::ToggleMute),
        "mic" => app.qs.send(QsCommand::ToggleMic),
        "snip" => {
            user::open("ms-screenclip:", None);
            close = true;
        }
        // No public switch for these: open their settings page.
        "night" => {
            user::open("ms-settings:nightlight", None);
            close = true;
        }
        "output" => {
            user::open("ms-settings:sound", None);
            close = true;
        }
        // the sound outputs page of the quick settings
        "outputs" => {
            app.qs.send(QsCommand::RefreshOutputs);
            ui.set_qs_out(true);
            ui.set_qs_open(true);
        }
        "outputs-back" => ui.set_qs_out(false),
        "saver" => {
            user::open("ms-settings:batterysaver", None);
            close = true;
        }
        // Windows' own panels for these: Win+K, Win+P, Win+Ctrl+L
        "cast" => {
            user::chord(&[0x5B, 0x4B]);
            close = true;
        }
        "project" => {
            user::chord(&[0x5B, 0x50]);
            close = true;
        }
        "captions" => {
            user::chord(&[0x5B, 0x11, 0x4C]);
            close = true;
        }
        "lock" => {
            close = true;
            qs::lock();
        }
        other => tracing::debug!("qs action {other}"),
    }
    if close {
        ui.set_qs_open(false);
    }
}

// ---------------------------------------------------------------- Start

fn spawn_launcher() -> (Arc<Mutex<Launch>>, std::sync::mpsc::Sender<()>) {
    let data = Arc::new(Mutex::new(Launch::default()));
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let d = data.clone();
    let _ = std::thread::Builder::new().name("orion-launcher".into()).spawn(move || {
        launcher::init_thread();
        let mut all_at: Option<Instant> = None;
        loop {
            let pins = launcher::taskbar_pins(32);
            let recent = launcher::recent(6, 24);
            {
                let mut g = d.lock().unwrap();
                g.pins = pins;
                g.recent = recent;
                g.rev += 1;
            }
            // The full app list is slower to build; refresh it now and then.
            if all_at.is_none_or(|t| t.elapsed() > Duration::from_secs(600)) {
                let all = launcher::all_apps(24);
                all_at = Some(Instant::now());
                let mut g = d.lock().unwrap();
                g.all = all;
                g.rev += 1;
            }
            match rx.recv_timeout(Duration::from_secs(120)) {
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                _ => while rx.try_recv().is_ok() {},
            }
        }
    });
    (data, tx)
}

fn icon_of(cache: &mut HashMap<String, Image>, key: &str, icon: &Option<IconImage>) -> Option<Image> {
    if let Some(i) = cache.get(key) {
        return Some(i.clone());
    }
    let i = icon.as_ref()?;
    let img = rgba_image(i.width, i.height, &i.rgba);
    cache.insert(key.to_string(), img.clone());
    Some(img)
}

fn when_text(t: Option<SystemTime>) -> String {
    let Some(t) = t else { return String::new() };
    let secs = SystemTime::now().duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    match secs {
        0..=59 => "now".into(),
        60..=3599 => format!("{} min", secs / 60),
        3600..=86_399 => format!("{} h", secs / 3600),
        86_400..=172_799 => "yesterday".into(),
        _ => format!("{} days", secs / 86_400),
    }
}

/// Copy the worker's lists into Start (and the bar's default pins).
fn update_launch(app: &mut App) {
    let g = app.launch.lock().unwrap();
    if g.rev == app.launch_rev {
        return;
    }
    app.launch_rev = g.rev;
    let cache = &mut app.start_icons;
    let to_app = |cache: &mut HashMap<String, Image>, l: &LaunchItem| {
        let icon = icon_of(cache, &l.target, &l.icon);
        StartApp { name: l.name.clone().into(), has_icon: icon.is_some(), icon: icon.unwrap_or_default(), web: false, ..Default::default() }
    };
    let pins_src: Vec<&LaunchItem> = if g.pins.is_empty() { g.all.iter().take(18).collect() } else { g.pins.iter().collect() };
    let pinned: Vec<StartApp> = pins_src.iter().map(|l| to_app(cache, l)).collect();
    let all: Vec<StartApp> = g.all.iter().map(|l| to_app(cache, l)).collect();
    let recent: Vec<RecentItem> = g
        .recent
        .iter()
        .map(|l| {
            let icon = icon_of(cache, &l.target, &l.icon);
            let when = when_text(l.when);
            let sub = match (l.detail.is_empty(), when.is_empty()) {
                (false, false) => format!("{} · {}", l.detail, when),
                (false, true) => l.detail.clone(),
                _ => when,
            };
            RecentItem { name: l.name.clone().into(), sub: sub.into(), has_icon: icon.is_some(), icon: icon.unwrap_or_default() }
        })
        .collect();
    app.start_pins = pins_src.iter().map(|l| l.target.clone()).collect();
    app.start_all = g.all.iter().map(|l| (l.name.clone(), l.target.clone())).collect();
    app.start_recent = g.recent.iter().map(|l| (l.name.clone(), l.target.clone())).collect();
    let tb: Vec<(String, String, String, Option<Image>)> = g
        .pins
        .iter()
        .filter_map(|l| {
            let exe = l.exe.clone()?;
            Some((exe, l.name.clone(), l.target.clone(), icon_of(cache, &l.target, &l.icon)))
        })
        .collect();
    drop(g);
    let pins_changed = tb.iter().map(|p| &p.0).ne(app.taskbar_pins.iter().map(|p| &p.0));
    app.taskbar_pins = tb;
    if pins_changed {
        app.apps_key.clear();
    }
    for b in &app.bars {
        b.ui.set_start_pinned(slint::ModelRc::new(slint::VecModel::from(pinned.clone())));
        b.ui.set_start_all(slint::ModelRc::new(slint::VecModel::from(all.clone())));
        b.ui.set_start_recent(slint::ModelRc::new(slint::VecModel::from(recent.clone())));
    }
}

/// Apps whose name starts with the query first, then word starts, then
/// anywhere; recent files after apps.
fn start_search(app: &mut App, ui: &BarWindow, q: &str) {
    let raw = q.trim().to_string();
    let q = raw.to_lowercase();
    if q.is_empty() {
        app.start_results.clear();
        ui.set_start_results(slint::ModelRc::default());
        return;
    }
    let rank = |name: &str| -> Option<u8> {
        let n = name.to_lowercase();
        if n.starts_with(&q) {
            Some(0)
        } else if n.split([' ', '-', '_', '.']).any(|w| w.starts_with(&q)) {
            Some(1)
        } else if n.contains(&q) {
            Some(2)
        } else {
            None
        }
    };
    struct Hit {
        rank: u8,
        len: usize,
        name: String,
        target: String,
        kind: &'static str,
        detail: String,
    }
    let mut hits: Vec<Hit> = app
        .start_all
        .iter()
        .filter_map(|(name, target)| rank(name).map(|r| Hit { rank: r, len: name.len(), name: name.clone(), target: target.clone(), kind: "App", detail: String::new() }))
        .collect();
    hits.sort_by(|a, b| (a.rank, a.len).cmp(&(b.rank, b.len)));
    hits.truncate(5);
    // settings of Orion itself
    let mut sets: Vec<Hit> = SETTING_HITS
        .iter()
        .filter_map(|(name, page, help)| {
            let r = rank(name).or_else(|| help.to_lowercase().contains(&q).then_some(3))?;
            Some(Hit { rank: r + 5, len: name.len(), name: name.to_string(), target: format!("orion-settings:{page}"), kind: "Setting", detail: help.to_string() })
        })
        .collect();
    sets.sort_by(|a, b| (a.rank, a.len).cmp(&(b.rank, b.len)));
    hits.extend(sets.into_iter().take(2));
    for (name, target) in &app.start_recent {
        if hits.len() >= 7 {
            break;
        }
        if let Some(r) = rank(name) {
            let folder = std::path::Path::new(target).parent().map(|p| p.display().to_string()).unwrap_or_default();
            hits.push(Hit { rank: r + 10, len: 0, name: name.clone(), target: target.clone(), kind: "File", detail: folder });
        }
    }
    // `key words` searches a quick-link site first; the web always last
    let web = |template: &str, words: &str| template.replace("{q}", &config::url_encode(words));
    if let Some((key, words)) = raw.split_once(' ') {
        let (key, words) = (key.to_lowercase(), words.trim());
        if let Some(l) = app.cfg.search.quick_links.iter().find(|l| l.key == key) {
            if !words.is_empty() {
                let detail = format!("Opens {} in your browser.", l.name);
                hits.insert(0, Hit { rank: 0, len: 0, name: format!("Search {} for \u{201c}{words}\u{201d}", l.name), target: web(&l.url, words), kind: "Quick link", detail });
            }
        }
    }
    hits.truncate(7);
    let engine = app.cfg.search.engine_name();
    hits.push(Hit {
        rank: 99,
        len: 0,
        name: format!("Search the web for \u{201c}{raw}\u{201d}"),
        target: web(app.cfg.search.engine_url(), &raw),
        kind: "Web search",
        detail: format!("Opens {engine} in your browser."),
    });
    let items: Vec<StartApp> = hits
        .iter()
        .map(|h| {
            let icon = app.start_icons.get(&h.target).cloned();
            let acts: Vec<SharedString> = result_actions(&h.target).iter().map(|a| SharedString::from(*a)).collect();
            let detail = if h.kind == "App" { app_detail(&h.target) } else { h.detail.clone() };
            StartApp {
                name: h.name.clone().into(),
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
                web: h.target.starts_with("http"),
                kind: h.kind.into(),
                detail: detail.into(),
                actions: slint::ModelRc::new(slint::VecModel::from(acts)),
            }
        })
        .collect();
    app.start_results = hits.into_iter().map(|h| h.target).collect();
    ui.set_start_results(slint::ModelRc::new(slint::VecModel::from(items)));
}

/// Orion's own settings, findable from Start: (name, page, what it does).
const SETTING_HITS: [(&str, i32, &str); 20] = [
    ("Start with Windows", 0, "Open Orion when you sign in."),
    ("Your name", 0, "Used in the greeting."),
    ("Replace the Windows taskbar", 0, "Hide it while Orion runs."),
    ("Keep windows below the bar", 0, "Maximised windows start under the islands."),
    ("Orion Start", 0, "The Windows key opens Orion's Start."),
    ("Peek on hover", 1, "Resting the pointer shows a small peek."),
    ("Background tray icons", 1, "The apps' tray icons in the home panel."),
    ("Memory island", 1, "RAM use on the left of the bar."),
    ("Wallpaper pill", 1, "See and change your wallpaper from the bar."),
    ("Apps shown", 1, "How many recent apps the bar keeps."),
    ("Do not disturb", 1, "New notifications stay quiet."),
    ("Colours from the wallpaper", 2, "Tint the islands with the wallpaper's colour."),
    ("Accent colour", 2, "Colour of the islands and highlights."),
    ("Home panel layout", 3, "One scrolling list, or tiles."),
    ("Weather town", 3, "Where the weather is for."),
    ("Calendars", 3, "Add a calendar's private iCal link."),
    ("Timer and focus presets", 3, "The minutes offered for timers."),
    ("Web search engine", 4, "Google, DuckDuckGo, Bing or Brave."),
    ("Quick links", 4, "Type a key and words to search a site."),
    ("Game mode", 5, "Hide and stay still while you play."),
];

/// What the search preview offers for a result; the first is what Enter does.
fn result_actions(target: &str) -> &'static [&'static str] {
    if target.starts_with("orion-settings:") {
        &["Open in settings"]
    } else if target.starts_with("http") {
        &["Search", "Copy link"]
    } else if target.to_lowercase().starts_with("shell:") {
        &["Open", "Run as administrator"]
    } else if target.to_lowercase().ends_with(".exe") || target.to_lowercase().ends_with(".lnk") {
        &["Open", "Run as administrator", "Show in folder"]
    } else {
        &["Open", "Show in folder"]
    }
}

/// Where an app lives, for the preview: "Microsoft Store app", or its folder.
fn app_detail(target: &str) -> String {
    if target.to_lowercase().starts_with("shell:") {
        return "Microsoft Store app".into();
    }
    let p = std::path::Path::new(target);
    match p.parent() {
        Some(d) => d.display().to_string(),
        None => String::new(),
    }
}

/// A preview action on result `i` (k indexes `result_actions`).
fn start_action(app: &mut App, i: usize, k: usize) {
    let Some(t) = app.start_results.get(i).cloned() else { return };
    let Some(&act) = result_actions(&t).get(k) else { return };
    for b in &mut app.bars {
        b.prev_fg = None;
    }
    match act {
        "Run as administrator" => user::run_as_admin(&t),
        "Show in folder" => user::show_in_folder(&t),
        "Copy link" => app.stash.send(stash::Command::Copy(t.clone())),
        _ => open_target(app, &t),
    }
}

/// Open what a Start entry points at: a file, app or address, or one of
/// Orion's own settings pages.
fn open_target(app: &mut App, t: &str) {
    if let Some(page) = t.strip_prefix("orion-settings:") {
        settings::open(app, page.parse().unwrap_or(0));
    } else {
        user::open(t, None);
    }
}

/// Lock and sleep act at once; restart and shut down need a second click
/// within a few seconds.
fn start_power(app: &mut App, ui: &BarWindow, p: &str) {
    match p {
        "lock" => {
            ui.invoke_close_start();
            qs::lock();
        }
        "sleep" => {
            ui.invoke_close_start();
            qs::sleep();
        }
        "restart" | "shutdown" => {
            let now = Instant::now();
            if app.armed.as_ref().is_some_and(|(a, until)| a == p && now < *until) {
                app.armed = None;
                tracing::info!("power: {p}");
                qs::power(p == "restart");
            } else {
                app.armed = Some((p.to_string(), now + Duration::from_secs(3)));
            }
        }
        _ => {}
    }
}

/// Colours from the wallpaper (or the accent), dark or light, subtle or rich,
/// sent to every window.
fn rebuild_theme(app: &mut App) {
    let a = &app.cfg.appearance;
    let (r, g, b) = match (a.wallpaper_colors, app.wp_rgb) {
        (true, Some(c)) => c,
        _ => parse_hex_color(&a.accent).unwrap_or((0x8a, 0xb4, 0xff)),
    };
    app.light = match a.theme.as_str() {
        "light" => true,
        "auto" => user::apps_use_light(),
        _ => false,
    };
    app.theme = Theme::build(r, g, b, app.light, a.tint == "rich");
    if false {
        // let the frosted blur show through the islands and panels
        let t = &mut app.theme;
        // see-through and a touch paler, the blur behind doing the work
        // (Charles: the frosted look was far too dark)
        let lift = |c: &mut (u8, u8, u8, u8), k: f32| {
            c.0 = (c.0 as f32 + (255.0 - c.0 as f32) * k) as u8;
            c.1 = (c.1 as f32 + (255.0 - c.1 as f32) * k) as u8;
            c.2 = (c.2 as f32 + (255.0 - c.2 as f32) * k) as u8;
        };
        for c in [&mut t.island_top, &mut t.island_bottom] {
            if !app.light {
                lift(c, 0.10);
            }
            c.3 = if app.light { 0xb0 } else { 0xa4 };
        }
        for c in [&mut t.panel_mid, &mut t.panel_bottom] {
            if !app.light {
                lift(c, 0.08);
            }
            c.3 = if app.light { 0xa0 } else { 0x98 };
        }
    }
    for bar in &app.bars {
        apply_theme(&bar.ui, &app.theme);
        bar.ui.global::<Ink>().set_light(app.light);
    }
    if let Some(ui) = app.settings.as_ref() {
        settings::theme(ui, app);
    }
    chat::theme(app);
}

/// Size (Small, Normal, Large, Larger): every window is drawn at the
/// monitor's own scale times the chosen factor, so everything grows together.
/// Applied only when the setting changes (and once to a newly opened
/// settings or chat window): re-applying it every second fought Windows'
/// own scale and made everything jump (v12).
fn apply_size(app: &mut App) {
    let f = app.cfg.appearance.size_factor();
    let (reserve, game) = (app.cfg.shell.reserve_top && !app.cfg.shell.auto_hide, app.game);
    let dock = app.cfg.shell.dock_bottom;
    if (f - app.size_applied).abs() > 0.001 {
        app.size_applied = f;
        app.size_win = (false, false);
        for bar in &mut app.bars {
            let want = bar.mon.scale * f;
            if (bar.ui.window().scale_factor() - want).abs() > 0.001 {
                bar.ui.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: want });
                prepare_bar(bar, reserve, game, dock);
                bar.planner.reset();
            }
        }
    }
    let Some(base) = app.bars.first().map(|b| b.mon.scale) else { return };
    let want = base * f;
    let fit = |w: &slint::Window, lw: f32, lh: f32| {
        if (w.scale_factor() - want).abs() > 0.001 {
            w.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: want });
            w.set_size(slint::PhysicalSize::new((lw * want).round() as u32, (lh * want).round() as u32));
        }
    };
    match app.settings.as_ref() {
        Some(ui) if !app.size_win.0 => {
            fit(ui.window(), 900.0, 664.0);
            app.size_win.0 = true;
        }
        None => app.size_win.0 = false,
        _ => {}
    }
    match app.chat.ui.as_ref() {
        Some(ui) if !app.size_win.1 => {
            fit(ui.window(), 560.0, 640.0);
            app.size_win.1 = true;
        }
        None => app.size_win.1 = false,
        _ => {}
    }
}

/// The tint laid over the blur: the island colour, mostly see-through.
fn glass_tint(app: &App, alpha: u8) -> u32 {
    let (r, g, b, _) = app.theme.panel_mid;
    ((alpha as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

/// Frosted glass under the islands and panels (and the settings and chat
/// windows), and the optional frosted strip behind the whole bar.
fn apply_glass(app: &mut App) {
    // The islands stay solid: blurring under them meant a window the size
    // of the bar's overlay, and twice it blurred most of the screen.
    let on = false;
    let want = (on, glass_tint(app, 0x28));
    let strip_on = app.cfg.appearance.frosted && !app.game;
    let strip_tint = glass_tint(app, if app.light { 0x40 } else { 0x30 });
    for bar in &mut app.bars {
        let Some(h) = bar.hwnd else { continue };
        if bar.glass_set.is_none() {
            // never blur the bar's own window: Windows blurs all of it,
            // whatever its shape (v12 bug)
            glass::set(h, false, 0);
        }
        if bar.glass_set != Some(want) {
            bar.glass_set = Some(want);
            if !want.0 {
                bar.pane = None;
            }
        }
        let (x, y, w, bh) = bar.rect;
        if want.0 {
            match bar.pane.as_mut() {
                Some(p) => p.update(x, y, w, bh, want.1, Some(h)),
                None => {
                    bar.pane = glass::Strip::pane(x, y, w, bh, want.1);
                    bar.planner.reset();
                }
            }
        }
        let hgt = (RESERVE_H * bar.scale).round() as i32;
        let off = (hgt as f32 * bar.hide_k) as i32;
        let ys = if bar.docked { y + bh - hgt + off } else { y - off };
        if strip_on {
            match bar.strip.as_mut() {
                Some(s) => s.update(x, ys, w, hgt, strip_tint, Some(h)),
                None => bar.strip = glass::Strip::new(x, ys, w, hgt, strip_tint),
            }
        } else {
            bar.strip = None;
        }
    }
    // settings and chat: no blur for now (their see-through corners and
    // the neck above them would blur as squares)
    let set_win = |w: &slint::Window, last: &mut Option<(bool, u32)>| {
        if let Some(h) = window_hwnd(w) {
            if last.is_none() {
                *last = Some((false, 0));
                glass::set(h, false, 0);
            }
        }
    };
    let (mut a, mut b) = app.glass_win;
    match app.settings.as_ref() {
        Some(ui) => set_win(ui.window(), &mut a),
        None => a = None,
    }
    match app.chat.ui.as_ref() {
        Some(ui) => set_win(ui.window(), &mut b),
        None => b = None,
    }
    app.glass_win = (a, b);
}

fn update_wallpaper(app: &mut App) {
    if !app.cfg.appearance.wallpaper_colors {
        return;
    }
    let got = app.wp_result.lock().unwrap().take();
    if let Some(((r, g, b), key)) = got {
        if key != app.wp_key {
            app.wp_key = key;
            app.wp_rgb = Some((r, g, b));
            load_wallpapers(app, false);
            tracing::info!("theme from wallpaper colour ({r}, {g}, {b})");
            rebuild_theme(app);
        }
    }
    if Instant::now() >= app.wp_next {
        app.wp_next = Instant::now() + WALLPAPER_EVERY;
        let out = app.wp_result.clone();
        let behind = app.cfg.appearance.island_color != "main";
        std::thread::spawn(move || {
            if let Some(r) = wallpaper::main_color(behind) {
                *out.lock().unwrap() = Some(r);
            }
        });
    }
}

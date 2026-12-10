use orion_core::config::{self, parse_hex_color, Config};
use orion_core::layout::{overlay_height, HitRect as Hit, RegionPlanner, RESERVE_H};
use orion_core::theme::{hsl, rgb_to_hsl, Rgba, Theme};
use orion_platform::win::apps::{self, OpenApp};
use orion_platform::win::audio::{self, Meter};
use orion_platform::win::media::{self, MediaCommand, MediaHandle};
use orion_platform::win::monitors::{self, Monitor};
use orion_platform::win::notify::{self, Notif};
use orion_platform::win::overlay;
use orion_platform::win::shell::{self, AppBar};
use orion_platform::win::weather::{self, Sky};
use orion_platform::win::{game, power, sysinfo, taskbar, user, wallpaper, RawHwnd};
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::WinitWindowAccessor;
use slint::{Color, ComponentHandle, Image, Model, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

slint::include_modules!();

const WALLPAPER_EVERY: Duration = Duration::from_secs(60);
const PEEK_FOR: Duration = Duration::from_secs(5);
const MENU_W: f32 = 252.0;

struct Entry {
    exe: String,
    hwnd: Option<RawHwnd>,
    pinned: bool,
}

struct Bar {
    ui: BarWindow,
    mon: Monitor,
    hwnd: Option<RawHwnd>,
    appbar: Option<AppBar>,
    planner: RegionPlanner,
    scale: f32,
    /// Physical rectangle the overlay must occupy.
    rect: (i32, i32, i32, i32),
    /// Last targets reported by the UI (logical px), for outside-click tests.
    hits: Vec<Hit>,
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
    charging: bool,
    mem_visible: bool,
    mem_pct: String,
    mem_used: String,
    mem_frac: f32,
    has_media: bool,
    title: String,
    artist: String,
    elapsed: String,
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
    focus_frac: f32,
    notif_denied: bool,
    notif_peek: bool,
    peek_kind: i32,
    peek_title: String,
    peek_body: String,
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
    apps_key: Vec<(String, bool, bool)>,
    apps_model: Vec<AppItem>,
    icons: HashMap<String, Option<Image>>,
    media: MediaHandle,
    media_rev: u64,
    media_pos: (u64, Instant),
    artwork: Option<Image>,
    glow: Rgba,
    texts: Texts,
    game: bool,
    game_ticks: u8,
    theme: Theme,
    wp_key: String,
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
    passthrough_until: Option<Instant>,
    mouse_was_down: bool,
    menu_target: (String, i32),
}

type Shared = Rc<RefCell<App>>;

fn color(c: Rgba) -> Color {
    Color::from_argb_u8(c.3, c.0, c.1, c.2)
}

fn rgba_image(w: u32, h: u32, rgba: &[u8]) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba, w, h))
}

pub fn run() {
    let _log_guard = init_logging();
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
    tracing::info!("config: {cfg:?}");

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
    let app: Shared = Rc::new(RefCell::new(App {
        cfg_mtime: mtime(&path),
        cfg,
        bars: Vec::new(),
        entries: Vec::new(),
        apps_key: Vec::new(),
        apps_model: Vec::new(),
        icons: HashMap::new(),
        media: media::spawn(),
        media_rev: u64::MAX,
        media_pos: (0, Instant::now()),
        artwork: None,
        glow: (0x5f, 0x2d, 0x31, 255),
        texts: Texts::default(),
        game: false,
        game_ticks: 0,
        theme: Theme::from_accent(r, g, b),
        wp_key: String::new(),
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
        passthrough_until: None,
        mouse_was_down: false,
        menu_target: (String::new(), -1),
    }));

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
    {
        let mut a = app.borrow_mut();
        for b in &mut a.bars {
            if let Some(ab) = b.appbar.as_mut() {
                ab.release();
            }
        }
    }
    taskbar::restore();
    tracing::info!("clean exit");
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
    ui.window()
        .with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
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
}

fn apply_config_to_ui(ui: &BarWindow, cfg: &Config) {
    ui.set_timer_presets(slint::ModelRc::new(slint::VecModel::from(
        cfg.panel.timer_presets.iter().map(|&m| m as i32).collect::<Vec<_>>(),
    )));
    ui.set_focus_presets(slint::ModelRc::new(slint::VecModel::from(
        cfg.panel.focus_presets.iter().map(|&m| m as i32).collect::<Vec<_>>(),
    )));
}

/// Run `f` with the app state, unless it is busy (re-entrant UI callback).
fn with_app(w: &Weak<RefCell<App>>, f: impl FnOnce(&mut App)) {
    if let Some(rc) = w.upgrade() {
        if let Ok(mut app) = rc.try_borrow_mut() {
            f(&mut app);
        }
    }
}

fn make_bar(shared: &Shared, mon: Monitor) -> Bar {
    let ui = BarWindow::new().expect("create window");
    let weak: Weak<RefCell<App>> = Rc::downgrade(shared);

    {
        let w = weak.clone();
        ui.on_app_clicked(move |i| {
            with_app(&w, |app| {
                let Some(e) = app.entries.get(i as usize) else { return };
                match e.hwnd {
                    Some(h) => apps::activate(h),
                    None => launch(&e.exe),
                }
            })
        });
    }
    ui.on_start_clicked(apps::open_start);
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
    ui.on_weather_clicked(|| {});

    if let Ok(app) = shared.try_borrow() {
        apply_theme(&ui, &app.theme);
        apply_config_to_ui(&ui, &app.cfg);
        ui.set_glow(color(app.glow));
        ui.set_apps(slint::ModelRc::new(slint::VecModel::from(app.apps_model.clone())));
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
        hits: Vec::new(),
    }
}

fn launch(exe: &str) {
    if let Err(err) = std::process::Command::new(exe).spawn() {
        tracing::warn!("cannot launch {exe}: {err}");
    }
}

fn mi(id: &str, label: &str, icon: &str) -> MenuItem {
    MenuItem { id: id.into(), label: label.into(), icon: icon.into(), header: false, danger: false, checked: false }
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
            let tb = if taskbar::is_hidden() { "Show Windows taskbar" } else { "Hide Windows taskbar" };
            items.push(mi("taskbar", tb, "taskbar"));
            if !app.cfg.appearance.show_memory {
                items.push(mi("show-memory", "Show memory", "chip"));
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
        "start" => {
            items.push(header("Start", "taskbar"));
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
            if e.hwnd.is_some() {
                items.push(MenuItem { danger: true, ..mi("app-close", "Close window", "close") });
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
    let path = config::config_path();
    match id {
        "settings" | "weather-town" => {
            if id == "weather-town" && app.cfg.weather.town.trim().is_empty() {
                // Leave an obvious spot to type into.
                app.cfg.weather.town = String::new();
                save_config(app);
            }
            user::open("notepad.exe", Some(&format!("\"{}\"", path.display())));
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
        "hide-memory" | "show-memory" => {
            app.cfg.appearance.show_memory = id == "show-memory";
            save_config(app);
        }
        "datetime" => user::open("ms-settings:dateandtime", None),
        "sound" => user::open("ms-settings:sound", None),
        "win-settings" => user::open("ms-settings:", None),
        "explorer" => user::open("explorer.exe", None),
        "app-new" | "app-pin" | "app-unpin" | "app-close" => {
            let i = app.menu_target.1;
            let Some(e) = app.entries.get(i as usize) else { return };
            let (exe, hwnd) = (e.exe.clone(), e.hwnd);
            match id {
                "app-new" => launch(&exe),
                "app-close" => {
                    if let Some(h) = hwnd {
                        user::close_window(h);
                    }
                }
                "app-pin" => {
                    if !app.cfg.apps.pinned.iter().any(|p| p.eq_ignore_ascii_case(&exe)) {
                        app.cfg.apps.pinned.push(exe);
                    }
                    save_config(app);
                    app.apps_key.clear();
                }
                _ => {
                    app.cfg.apps.pinned.retain(|p| !p.eq_ignore_ascii_case(&exe));
                    save_config(app);
                    app.apps_key.clear();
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
            let bar = make_bar(shared, *m);
            shared.borrow_mut().bars.push(bar);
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
    let reserve = app.cfg.shell.reserve_top;
    let game = app.game;
    for bar in &mut app.bars {
        prepare_bar(bar, reserve, game);
    }
}

/// Idempotent: finds the HWND once it exists, styles it, places it over the
/// top of its monitor and reserves the strip. Never re-sends unchanged state.
fn prepare_bar(bar: &mut Bar, reserve_top: bool, game: bool) {
    let scale = bar.ui.window().scale_factor();
    bar.scale = if scale > 0.0 { scale } else { bar.mon.scale };
    let h_logical = overlay_height(bar.mon.h as f32 / bar.scale);
    bar.rect = (bar.mon.x, bar.mon.y, bar.mon.w, (h_logical * bar.scale).round() as i32);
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
    if reserve_top {
        if bar.appbar.is_none() {
            bar.appbar = AppBar::new();
        }
        if let Some(ab) = bar.appbar.as_mut() {
            ab.reserve_top(x, y, w, (RESERVE_H * bar.scale).round() as i32);
        }
    }
}

/// 30 Hz: follow the islands' target rectangles with the window region, and
/// close menus/panels when the user clicks somewhere else.
fn tick_region(shared: &Shared) {
    let Ok(mut app) = shared.try_borrow_mut() else { return };
    let app = &mut *app;
    let (reserve, game) = (app.cfg.shell.reserve_top, app.game);
    let now = Instant::now();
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
            prepare_bar(bar, reserve, game);
            continue;
        }
        let rects: Vec<Hit> = bar
            .ui
            .get_hit_rects()
            .iter()
            .map(|r| Hit { x: r.x, y: r.y, w: r.w, h: r.h, r: r.r })
            .collect();
        if let (Some(region), Some(h)) = (bar.planner.update(&rects, now), bar.hwnd) {
            overlay::set_region(h, &region, bar.scale);
        }
        bar.hits = rects;
    }

    // A click outside every island closes open menus and panels (the
    // overlay never sees those clicks, they go to the app underneath).
    let anything_open = app.bars.iter().any(|b| b.ui.get_menu_open() || b.ui.get_pill_open());
    let down = anything_open && user::mouse_down();
    if down && !app.mouse_was_down {
        let (cx, cy) = user::cursor();
        let inside = app.bars.iter().any(|b| {
            let lx = (cx - b.mon.x) as f32 / b.scale;
            let ly = (cy - b.mon.y) as f32 / b.scale;
            b.hits.iter().any(|r| !r.is_empty() && lx >= r.x && lx <= r.x + r.w && ly >= r.y && ly <= r.y + r.h)
        });
        if !inside {
            for b in &app.bars {
                b.ui.invoke_close_menu();
                b.ui.set_pill_open(false);
                b.ui.set_panel_view(0);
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

fn clock_in(d: Duration) -> String {
    (chrono::Local::now() + chrono::Duration::from_std(d).unwrap_or_default()).format("%H:%M").to_string()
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
        time: sysinfo::time_text("HH:mm"),
        date_short: sysinfo::date_text("ddd d"),
        date_long: sysinfo::date_text("dddd d MMMM"),
        greeting: if name.is_empty() { hello.to_string() } else { format!("{hello}, {name}") },
        ..Default::default()
    };
    if let Some(b) = power::battery() {
        t.battery = format!("{}%", b.percent);
        t.battery_frac = b.percent as f32 / 100.0;
        t.charging = b.charging;
    }
    if let Some(m) = sysinfo::memory() {
        t.mem_visible = app.cfg.appearance.show_memory;
        t.mem_pct = format!("{}%", m.percent);
        t.mem_used = format!("{:.1} GB", m.used_bytes as f64 / (1u64 << 30) as f64);
        t.mem_frac = m.percent as f32 / 100.0;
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
    t.progress = if snap.duration_ms > 0 { (pos as f32 / snap.duration_ms as f32).clamp(0.0, 1.0) } else { 0.0 };
    // Round so a paused or unknown track does not cause redraws.
    t.progress = (t.progress * 400.0).round() / 400.0;

    // ---- weather ----
    if let Some(w) = app.weather.lock().unwrap().current.clone() {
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
            if let Some(n) = fresh.iter().find(|n| unix_now - n.time < 30) {
                let body = if n.body.is_empty() { n.app.clone() } else { format!("{} · {}", n.app, n.body) };
                app.alert = Some(Alert {
                    kind: 1,
                    title: n.title.clone(),
                    body,
                    image: logo_image(&mut app.logos, n),
                    until: now + PEEK_FOR,
                });
            }
        }
        for n in &notes.items {
            app.seen.insert(n.id);
        }
        app.notes_primed = true;
        let key: Vec<(u32, String)> = notes.items.iter().take(3).map(|n| (n.id, ago(unix_now - n.time))).collect();
        if key != app.notes_key {
            let items: Vec<NotifItem> = notes
                .items
                .iter()
                .take(3)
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
            app.notes_key = key;
            for b in &app.bars {
                b.ui.set_notifs(slint::ModelRc::new(slint::VecModel::from(items.clone())));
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
        push!(battery_frac, set_battery_frac);
        push!(charging, set_battery_charging);
        push!(mem_visible, set_mem_visible);
        push!(mem_pct, set_mem_pct_text);
        push!(mem_used, set_mem_used_text);
        push!(mem_frac, set_mem_frac);
        push!(has_media, set_has_media);
        push!(title, set_media_title);
        push!(artist, set_media_artist);
        push!(elapsed, set_media_elapsed);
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
        push!(focus_frac, set_focus_frac);
        push!(notif_denied, set_notif_denied);
        push!(notif_peek, set_notif_peek);
        push!(peek_kind, set_peek_kind);
        push!(peek_title, set_peek_title);
        push!(peek_body, set_peek_body);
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
            ui.set_glow(color(app.glow));
        }
    }
}

fn tick_slow(shared: &Shared) {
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
    let recolour = new.appearance != app.cfg.appearance;
    if new.apps != app.cfg.apps {
        app.apps_key.clear();
    }
    app.cfg = new;
    for b in &app.bars {
        apply_config_to_ui(&b.ui, &app.cfg);
    }
    if recolour {
        app.wp_key.clear();
        app.wp_next = Instant::now();
    }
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

fn refresh_apps(app: &mut App) {
    let open: Vec<OpenApp> = apps::list_open();
    let fg = game::foreground_exe_name();
    let mut entries: Vec<(Entry, String)> = Vec::new();
    for p in &app.cfg.apps.pinned {
        let w = open.iter().find(|o| o.exe.eq_ignore_ascii_case(p));
        entries.push((Entry { exe: p.clone(), hwnd: w.map(|o| o.hwnd), pinned: true }, pretty_name(p, "")));
    }
    for o in open {
        if !entries.iter().any(|(e, _)| e.exe.eq_ignore_ascii_case(&o.exe)) {
            let name = pretty_name(&o.exe, &o.title);
            entries.push((Entry { exe: o.exe, hwnd: Some(o.hwnd), pinned: false }, name));
        }
    }
    let key: Vec<(String, bool, bool)> = entries
        .iter()
        .map(|(e, _)| (e.exe.clone(), e.hwnd.is_some(), fg.as_deref() == Some(file_name_lower(&e.exe).as_str())))
        .collect();
    if key == app.apps_key {
        // Window handles can change without the key changing.
        for ((e, _), old) in entries.into_iter().zip(app.entries.iter_mut()) {
            old.hwnd = e.hwnd;
        }
        return;
    }
    let items: Vec<AppItem> = key
        .iter()
        .zip(&entries)
        .map(|((exe, running, active), (_, name))| {
            let icon = app
                .icons
                .entry(exe.to_lowercase())
                .or_insert_with(|| apps::icon_rgba(exe).map(|i| rgba_image(i.width, i.height, &i.rgba)))
                .clone();
            AppItem {
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
                title: SharedString::from(name.as_str()),
                running: *running,
                active: *active,
            }
        })
        .collect();
    app.apps_key = key;
    app.entries = entries.into_iter().map(|(e, _)| e).collect();
    app.apps_model = items.clone();
    for bar in &app.bars {
        bar.ui.set_apps(slint::ModelRc::new(slint::VecModel::from(items.clone())));
    }
}

fn update_wallpaper(app: &mut App) {
    if !app.cfg.appearance.wallpaper_colors {
        return;
    }
    if let Some(((r, g, b), key)) = app.wp_result.lock().unwrap().take() {
        if key != app.wp_key {
            app.wp_key = key;
            app.theme = Theme::from_accent(r, g, b);
            tracing::info!("theme from wallpaper colour ({r}, {g}, {b})");
            for bar in &app.bars {
                apply_theme(&bar.ui, &app.theme);
            }
        }
    }
    if Instant::now() >= app.wp_next {
        app.wp_next = Instant::now() + WALLPAPER_EVERY;
        let out = app.wp_result.clone();
        std::thread::spawn(move || {
            if let Some(r) = wallpaper::main_color() {
                *out.lock().unwrap() = Some(r);
            }
        });
    }
}

use orion_core::config::{self, parse_hex_color, Config};
use orion_core::layout::{HitRect as Hit, RegionPlanner, OVERLAY_H, RESERVE_H};
use orion_core::theme::{hsl, rgb_to_hsl, Rgba, Theme};
use orion_platform::win::apps::{self, OpenApp};
use orion_platform::win::media::{self, MediaCommand, MediaHandle};
use orion_platform::win::monitors::{self, Monitor};
use orion_platform::win::overlay;
use orion_platform::win::shell::{self, AppBar};
use orion_platform::win::{game, power, sysinfo, taskbar, wallpaper, RawHwnd};
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::WinitWindowAccessor;
use slint::{Color, ComponentHandle, Image, Model, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

slint::include_modules!();

const WALLPAPER_EVERY: Duration = Duration::from_secs(30);

struct Entry {
    exe: String,
    hwnd: Option<RawHwnd>,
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
}

struct App {
    cfg: Config,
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
    taskbar_hidden: bool,
    theme: Theme,
    wp_key: String,
    wp_next: Instant,
    wp_result: Arc<Mutex<Option<((u8, u8, u8), String)>>>,
}

type Shared = Rc<RefCell<App>>;

fn color(c: Rgba) -> Color {
    Color::from_argb_u8(c.3, c.0, c.1, c.2)
}

pub fn run() {
    let _log_guard = init_logging();
    if std::env::args().any(|a| a == "--restore") {
        taskbar::restore();
        return;
    }
    std::panic::set_hook(Box::new(|info| {
        tracing::error!("panic: {info}");
        taskbar::restore();
    }));
    orion_platform::win::init_dpi_awareness();

    if taskbar::needs_recovery() {
        tracing::warn!("previous run left the taskbar hidden; restoring");
        taskbar::restore();
    }

    let cfg = Config::load_or_default(&config::config_path());
    tracing::info!("config: {cfg:?}");

    let (r, g, b) = parse_hex_color(&cfg.appearance.accent).unwrap_or((0xe5, 0x9b, 0xd8));
    let hide = cfg.shell.hide_taskbar;
    let app: Shared = Rc::new(RefCell::new(App {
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
        taskbar_hidden: false,
        theme: Theme::from_accent(r, g, b),
        wp_key: String::new(),
        wp_next: Instant::now(),
        wp_result: Arc::new(Mutex::new(None)),
    }));

    sync_monitors(&app);
    if hide {
        taskbar::hide();
        app.borrow_mut().taskbar_hidden = true;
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

fn make_bar(shared: &Shared, mon: Monitor) -> Bar {
    let ui = BarWindow::new().expect("create window");
    let weak: Weak<RefCell<App>> = Rc::downgrade(shared);

    {
        let w = weak.clone();
        ui.on_app_clicked(move |i| {
            let Some(rc) = w.upgrade() else { return };
            let Ok(app) = rc.try_borrow() else { return };
            let Some(e) = app.entries.get(i as usize) else { return };
            match e.hwnd {
                Some(h) => apps::activate(h),
                None => {
                    if let Err(err) = std::process::Command::new(&e.exe).spawn() {
                        tracing::warn!("cannot launch {}: {err}", e.exe);
                    }
                }
            }
        });
    }
    ui.on_start_clicked(apps::open_start);
    for (which, cmd) in [(0, MediaCommand::PlayPause), (1, MediaCommand::Next), (2, MediaCommand::Previous)] {
        let w = weak.clone();
        let f = move || {
            if let Some(rc) = w.upgrade() {
                if let Ok(app) = rc.try_borrow() {
                    app.media.send(cmd);
                }
            }
        };
        match which {
            0 => ui.on_play_pause(f),
            1 => ui.on_next(f),
            _ => ui.on_previous(f),
        }
    }
    ui.on_quit(|| {
        let _ = slint::quit_event_loop();
    });

    if let Ok(app) = shared.try_borrow() {
        apply_theme(&ui, &app.theme);
        ui.set_glow(color(app.glow));
        ui.set_apps(slint::ModelRc::new(slint::VecModel::from(app.apps_model.clone())));
    }
    ui.show().expect("show window");
    Bar { ui, mon, hwnd: None, appbar: None, planner: RegionPlanner::default(), scale: mon.scale, rect: (0, 0, 0, 0) }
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
    bar.rect = (bar.mon.x, bar.mon.y, bar.mon.w, (OVERLAY_H * bar.scale).round() as i32);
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

/// 30 Hz: follow the islands' target rectangles with the window region.
fn tick_region(shared: &Shared) {
    let Ok(mut app) = shared.try_borrow_mut() else { return };
    let app = &mut *app;
    let (reserve, game) = (app.cfg.shell.reserve_top, app.game);
    let now = Instant::now();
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
    }
}

fn fmt_mmss(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// 4 Hz: clock, memory, battery, media. Pushes only what changed.
fn tick_texts(shared: &Shared) {
    let Ok(mut app) = shared.try_borrow_mut() else { return };
    let app = &mut *app;
    if app.game {
        return;
    }
    let now = Instant::now();
    let hour: u32 = sysinfo::time_text("H").parse().unwrap_or(12);
    let mut t = Texts {
        time: sysinfo::time_text("HH:mm"),
        date_short: sysinfo::date_text("ddd d"),
        date_long: sysinfo::date_text("dddd d MMMM"),
        greeting: match hour {
            5..=11 => "Good morning",
            12..=17 => "Good afternoon",
            _ => "Good evening",
        }
        .into(),
        ..Default::default()
    };
    if let Some(b) = power::battery() {
        t.battery = format!("{}%", b.percent);
        t.battery_frac = b.percent as f32 / 100.0;
        t.charging = b.charging;
    }
    if let Some(m) = sysinfo::memory() {
        t.mem_visible = true;
        t.mem_pct = format!("{}%", m.percent);
        t.mem_used = format!("{:.1} GB", m.used_bytes as f64 / (1u64 << 30) as f64);
        t.mem_frac = m.percent as f32 / 100.0;
    }

    let snap = app.media.snapshot.lock().unwrap().clone();
    if snap.position_ms != app.media_pos.0 {
        app.media_pos = (snap.position_ms, now);
    }
    let mut new_art = false;
    if snap.track_rev != app.media_rev {
        app.media_rev = snap.track_rev;
        app.artwork = snap.artwork.as_ref().map(|a| {
            Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&a.rgba, a.width, a.height))
        });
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
    // Progress moves every tick while playing; round it so a paused or
    // unknown track does not cause redraws.
    t.progress = (t.progress * 400.0).round() / 400.0;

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
    let _ = shell::take(&shell::TASKBAR_CREATED); // enforce_hidden below handles it
    if shell::take(&shell::DISPLAY_CHANGED) {
        tracing::info!("display changed");
        sync_monitors(shared);
    }
    let Ok(mut app) = shared.try_borrow_mut() else { return };
    let app = &mut *app;

    update_game_mode(app);
    if app.game {
        return;
    }
    if app.taskbar_hidden {
        taskbar::enforce_hidden(); // only touches windows that became visible
    }
    for bar in &app.bars {
        if let Some(h) = bar.hwnd {
            let (x, y, w, hh) = bar.rect;
            overlay::enforce(h, x, y, w, hh);
        }
    }
    refresh_apps(app);
    update_wallpaper(app);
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
        entries.push((Entry { exe: p.clone(), hwnd: w.map(|o| o.hwnd) }, pretty_name(p, "")));
    }
    for o in open {
        if !entries.iter().any(|(e, _)| e.exe.eq_ignore_ascii_case(&o.exe)) {
            let name = pretty_name(&o.exe, &o.title);
            entries.push((Entry { exe: o.exe, hwnd: Some(o.hwnd) }, name));
        }
    }
    let key: Vec<(String, bool, bool)> = entries
        .iter()
        .map(|(e, _)| (e.exe.clone(), e.hwnd.is_some(), fg.as_deref() == Some(file_name_lower(&e.exe).as_str())))
        .collect();
    if key == app.apps_key {
        return;
    }
    let items: Vec<AppItem> = key
        .iter()
        .zip(&entries)
        .map(|((exe, running, active), (_, name))| {
            let icon = app
                .icons
                .entry(exe.to_lowercase())
                .or_insert_with(|| {
                    apps::icon_rgba(exe).map(|i| {
                        Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&i.rgba, i.width, i.height))
                    })
                })
                .clone();
            AppItem {
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
                title: name.clone().into(),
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
            for bar in &app.bars {
                apply_theme(&bar.ui, &app.theme);
            }
        }
    }
    if Instant::now() >= app.wp_next {
        app.wp_next = Instant::now() + WALLPAPER_EVERY;
        let out = app.wp_result.clone();
        std::thread::spawn(move || {
            if let Some(r) = wallpaper::accent() {
                *out.lock().unwrap() = Some(r);
            }
        });
    }
}

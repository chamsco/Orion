use orion_core::config::{self, parse_hex_color, Config};
use orion_core::layout::{Layout, RESERVE_H};
use orion_platform::win::apps::{self, OpenApp};
use orion_platform::win::media::{self, MediaCommand, MediaHandle};
use orion_platform::win::monitors::{self, Monitor};
use orion_platform::win::overlay;
use orion_platform::win::shell::{self, AppBar};
use orion_platform::win::{game, power, taskbar, wallpaper, RawHwnd};
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::WinitWindowAccessor;
use slint::{Color, ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

slint::include_modules!();

const SHRINK_DELAY: Duration = Duration::from_millis(280);
const WALLPAPER_EVERY: Duration = Duration::from_secs(30);

struct Entry {
    exe: String,
    hwnd: Option<RawHwnd>,
    title: String,
}

struct Bar {
    ui: BarWindow,
    mon: Monitor,
    hwnd: Option<RawHwnd>,
    appbar: Option<AppBar>,
    open: bool,
    shrink_at: Option<Instant>,
    layout: Layout,
    scale: f32,
}

struct App {
    cfg: Config,
    bars: Vec<Bar>,
    entries: Vec<Entry>,
    apps_key: Vec<(String, bool, bool)>,
    icons: HashMap<String, Option<Image>>,
    media: MediaHandle,
    media_rev: u64,
    media_pos: (u64, Instant),
    artwork: Option<Image>,
    game: bool,
    game_clear_ticks: u8,
    taskbar_hidden: bool,
    accent: Color,
    wp_key: String,
    wp_next: Instant,
    wp_result: Arc<Mutex<Option<((u8, u8, u8), String)>>>,
}

type Shared = Rc<RefCell<App>>;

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

    let accent = parse_hex_color(&cfg.appearance.accent)
        .map(|(r, g, b)| Color::from_rgb_u8(r, g, b))
        .unwrap_or(Color::from_rgb_u8(0x8a, 0xb4, 0xff));
    let hide = cfg.shell.hide_taskbar;
    let app: Shared = Rc::new(RefCell::new(App {
        cfg,
        bars: Vec::new(),
        entries: Vec::new(),
        apps_key: Vec::new(),
        icons: HashMap::new(),
        media: media::spawn(),
        media_rev: u64::MAX,
        media_pos: (0, Instant::now()),
        artwork: None,
        game: false,
        game_clear_ticks: 0,
        taskbar_hidden: false,
        accent,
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
    let fast = Timer::default();
    let a = app.clone();
    fast.start(TimerMode::Repeated, Duration::from_millis(200), move || tick_fast(&a));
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

fn make_bar(shared: &Shared, mon: Monitor, idx: usize) -> Bar {
    let ui = BarWindow::new().expect("create window");
    let weak: Weak<RefCell<App>> = Rc::downgrade(shared);

    {
        let w = weak.clone();
        ui.on_pill_open_changed(move |open| {
            let Some(rc) = w.upgrade() else { return };
            let Ok(mut app) = rc.try_borrow_mut() else { return };
            if let Some(bar) = app.bars.get_mut(idx) {
                if open {
                    bar.open = true;
                    bar.shrink_at = None;
                    apply_region(bar);
                } else {
                    bar.shrink_at = Some(Instant::now() + SHRINK_DELAY);
                }
            }
        });
    }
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
    for (setter, cmd) in [
        (0, MediaCommand::PlayPause),
        (1, MediaCommand::Next),
        (2, MediaCommand::Previous),
    ] {
        let w = weak.clone();
        let f = move || {
            if let Some(rc) = w.upgrade() {
                if let Ok(app) = rc.try_borrow() {
                    app.media.send(cmd);
                }
            }
        };
        match setter {
            0 => ui.on_play_pause(f),
            1 => ui.on_next(f),
            _ => ui.on_previous(f),
        }
    }
    ui.on_quit(|| {
        let _ = slint::quit_event_loop();
    });

    ui.show().expect("show window");
    Bar {
        ui,
        mon,
        hwnd: None,
        appbar: None,
        open: false,
        shrink_at: None,
        layout: Layout::default(),
        scale: mon.scale,
    }
}

/// Create/remove bars so there is exactly one per monitor, and refresh geometry.
fn sync_monitors(shared: &Shared) {
    let mons = monitors::list();
    let len = shared.borrow().bars.len();
    for (i, m) in mons.iter().enumerate() {
        if i >= len {
            let bar = make_bar(shared, *m, i);
            shared.borrow_mut().bars.push(bar);
        } else {
            let mut app = shared.borrow_mut();
            let bar = &mut app.bars[i];
            bar.mon = *m;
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
    let n = app.entries.len();
    let reserve = app.cfg.shell.reserve_top;
    let game = app.game;
    for bar in &mut app.bars {
        prepare_bar(bar, n, reserve, game);
    }
}

/// Idempotent: finds the HWND once it exists, styles it, places it, reserves
/// the top strip and applies layout + region.
fn prepare_bar(bar: &mut Bar, app_count: usize, reserve_top: bool, game: bool) {
    if bar.hwnd.is_none() {
        bar.hwnd = hwnd_of(&bar.ui);
        if let Some(h) = bar.hwnd {
            overlay::setup(h, bar.mon.x, bar.mon.y, bar.mon.w, bar.mon.h);
            if game {
                overlay::set_visible(h, false);
            }
        }
    }
    let Some(h) = bar.hwnd else { return };
    overlay::enforce(h, bar.mon.x, bar.mon.y, bar.mon.w, bar.mon.h);
    let scale = bar.ui.window().scale_factor();
    bar.scale = if scale > 0.0 { scale } else { bar.mon.scale };
    if reserve_top {
        if bar.appbar.is_none() {
            bar.appbar = AppBar::new();
        }
        if let Some(ab) = bar.appbar.as_mut() {
            ab.reserve_top(bar.mon.x, bar.mon.y, bar.mon.w, (RESERVE_H * bar.scale).round() as i32);
        }
    }
    relayout(bar, app_count);
}

fn relayout(bar: &mut Bar, app_count: usize) {
    let logical_w = bar.mon.w as f32 / bar.scale;
    let l = Layout::compute(logical_w, app_count);
    bar.layout = l;
    let ui = &bar.ui;
    ui.set_apps_x(l.apps.x);
    ui.set_apps_w(l.apps.w);
    ui.set_status_x(l.status.x);
    ui.set_status_w(l.status.w);
    ui.set_pill_x(l.pill.x);
    ui.set_pill_w(l.pill.w);
    ui.set_pill_open_x(l.pill_open.x);
    ui.set_pill_open_w(l.pill_open.w);
    ui.set_pill_open_h(l.pill_open.h);
    apply_region(bar);
}

fn apply_region(bar: &Bar) {
    if let Some(h) = bar.hwnd {
        overlay::set_region(h, &bar.layout.hit_regions(bar.open), bar.scale);
    }
}

fn tick_fast(shared: &Shared) {
    let Ok(mut app) = shared.try_borrow_mut() else { return };
    let app = &mut *app;
    let n = app.entries.len();
    let (reserve, game) = (app.cfg.shell.reserve_top, app.game);
    let now = Instant::now();
    for bar in &mut app.bars {
        if bar.hwnd.is_none() {
            prepare_bar(bar, n, reserve, game);
        }
        if let Some(t) = bar.shrink_at {
            if now >= t {
                bar.shrink_at = None;
                bar.open = false;
                apply_region(bar);
            }
        }
    }
    if app.game {
        return;
    }

    // text
    let clock = chrono::Local::now().format("%H:%M").to_string();
    let mut detail = chrono::Local::now().format("%a %-d %b").to_string();
    if let Some(b) = power::battery() {
        detail = format!("{detail} · {}%{}", b.percent, if b.charging { "+" } else { "" });
    }

    // media
    let snap = app.media.snapshot.lock().unwrap().clone();
    if snap.position_ms != app.media_pos.0 {
        app.media_pos = (snap.position_ms, now);
    }
    if snap.track_rev != app.media_rev {
        app.media_rev = snap.track_rev;
        app.artwork = snap.artwork.as_ref().map(|a| {
            Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&a.rgba, a.width, a.height))
        });
    }
    let pos = app.media_pos.0 + if snap.playing { now.duration_since(app.media_pos.1).as_millis() as u64 } else { 0 };
    let progress = if snap.duration_ms > 0 { (pos as f32 / snap.duration_ms as f32).clamp(0.0, 1.0) } else { 0.0 };

    for bar in &app.bars {
        let ui = &bar.ui;
        ui.set_clock(clock.clone().into());
        ui.set_detail(detail.clone().into());
        ui.set_accent(app.accent);
        ui.set_has_media(snap.has_session && !snap.title.is_empty());
        ui.set_media_title(snap.title.clone().into());
        ui.set_media_artist(snap.artist.clone().into());
        ui.set_playing(snap.playing);
        ui.set_progress(progress);
        ui.set_has_artwork(app.artwork.is_some());
        if let Some(img) = &app.artwork {
            ui.set_artwork(img.clone());
        }
    }
}

fn tick_slow(shared: &Shared) {
    // Window-procedure events first (no borrow needed).
    // Explorer restart brings the taskbar back; enforce_hidden below re-hides it.
    let _ = shell::take(&shell::TASKBAR_CREATED);
    let display = shell::take(&shell::DISPLAY_CHANGED);
    if display {
        sync_monitors(shared);
    }
    let Ok(mut app) = shared.try_borrow_mut() else { return };
    let app = &mut *app;

    update_game_mode(app);
    if app.game {
        return;
    }

    if app.taskbar_hidden {
        taskbar::enforce_hidden(); // cheap: only touches windows that became visible
    }

    // Keep overlays topmost and exactly over their monitors.
    for bar in &app.bars {
        if let Some(h) = bar.hwnd {
            overlay::enforce(h, bar.mon.x, bar.mon.y, bar.mon.w, bar.mon.h);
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
        in_game = listed || (!own && (game::fullscreen_busy() || shell::FULLSCREEN_APP.load(std::sync::atomic::Ordering::SeqCst)));
    }
    // Enter at once; leave only after two clear readings to avoid flicker.
    if in_game {
        app.game_clear_ticks = 0;
        if !app.game {
            app.game = true;
            tracing::info!("game mode on");
            for b in &app.bars {
                if let Some(h) = b.hwnd {
                    overlay::set_visible(h, false);
                }
            }
        }
    } else if app.game {
        app.game_clear_ticks += 1;
        if app.game_clear_ticks >= 2 {
            app.game = false;
            tracing::info!("game mode off");
            for b in &app.bars {
                if let Some(h) = b.hwnd {
                    overlay::set_visible(h, true);
                }
            }
        }
    }
}

fn file_name_lower(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase()
}

fn refresh_apps(app: &mut App) {
    let open: Vec<OpenApp> = apps::list_open();
    let fg = game::foreground_exe_name();
    let mut entries: Vec<Entry> = Vec::new();
    for p in &app.cfg.apps.pinned {
        let w = open.iter().find(|o| o.exe.eq_ignore_ascii_case(p));
        entries.push(Entry {
            exe: p.clone(),
            hwnd: w.map(|o| o.hwnd),
            title: w.map(|o| o.title.clone()).unwrap_or_else(|| file_name_lower(p)),
        });
    }
    for o in open {
        if !entries.iter().any(|e| e.exe.eq_ignore_ascii_case(&o.exe)) {
            entries.push(Entry { exe: o.exe, hwnd: Some(o.hwnd), title: o.title });
        }
    }
    let key: Vec<(String, bool, bool)> = entries
        .iter()
        .map(|e| (e.exe.clone(), e.hwnd.is_some(), fg.as_deref() == Some(file_name_lower(&e.exe).as_str())))
        .collect();
    if key == app.apps_key {
        return;
    }
    let count_changed = entries.len() != app.entries.len();
    let items: Vec<AppItem> = key
        .iter()
        .zip(&entries)
        .map(|((exe, running, active), e)| {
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
                title: e.title.clone().into(),
                running: *running,
                active: *active,
            }
        })
        .collect();
    app.apps_key = key;
    app.entries = entries;
    let n = app.entries.len();
    for bar in &mut app.bars {
        bar.ui.set_apps(slint::ModelRc::new(slint::VecModel::from(items.clone())));
        if count_changed {
            relayout(bar, n);
        }
    }
}

fn update_wallpaper(app: &mut App) {
    if !app.cfg.appearance.wallpaper_colors {
        return;
    }
    if let Some(((r, g, b), key)) = app.wp_result.lock().unwrap().take() {
        if key != app.wp_key {
            app.wp_key = key;
            app.accent = Color::from_rgb_u8(r, g, b);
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

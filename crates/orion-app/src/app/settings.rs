//! The settings window. Every control saves at once: the window's
//! properties are read back into a new `Config`, which is saved and applied
//! the same way as a hand edit of the file.
use super::*;

/// Keep in step with `accents` in settings.slint.
const ACCENTS: [&str; 7] = ["#8ab4ff", "#c4a1ff", "#ff9ec7", "#ff9f6e", "#f5d76e", "#7ee0a1", "#6fd6e8"];
const ENGINES: [&str; 4] = ["google", "duckduckgo", "bing", "brave"];

thread_local! {
    static ME: RefCell<Weak<RefCell<App>>> = RefCell::new(Weak::new());
}

pub(super) fn init(shared: &Shared) {
    ME.with(|m| *m.borrow_mut() = Rc::downgrade(shared));
}

fn presets_text(v: &[u32]) -> String {
    v.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(", ")
}

fn parse_presets(s: &str, old: &[u32]) -> Vec<u32> {
    let v: Vec<u32> = s
        .split([',', ' ', ';'])
        .filter_map(|x| x.trim().parse().ok())
        .filter(|&m| m > 0 && m <= 600)
        .take(6)
        .collect();
    if v.is_empty() {
        old.to_vec()
    } else {
        v
    }
}

fn links_model(cfg: &Config) -> slint::ModelRc<QuickLinkItem> {
    slint::ModelRc::new(slint::VecModel::from(
        cfg.search
            .quick_links
            .iter()
            .map(|l| QuickLinkItem { key: l.key.clone().into(), name: l.name.clone().into(), url: l.url.clone().into() })
            .collect::<Vec<_>>(),
    ))
}

/// A calendar link shortened for display: its site and the end of the path,
/// never the secret part in the middle.
fn short_link(l: &str) -> String {
    let rest = l.split_once("://").map(|x| x.1).unwrap_or(l);
    let host = rest.split('/').next().unwrap_or(rest);
    let last = rest.rsplit('/').next().unwrap_or("");
    if last.is_empty() || last == host { host.to_string() } else { format!("{host}/…/{last}") }
}

fn calendars_model(cfg: &Config) -> slint::ModelRc<SharedString> {
    slint::ModelRc::new(slint::VecModel::from(
        cfg.calendar.links.iter().map(|l| SharedString::from(short_link(l))).collect::<Vec<_>>(),
    ))
}

fn fill(ui: &SettingsWindow, cfg: &Config) {
    ui.set_calendars(calendars_model(cfg));
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    ui.set_start_with_windows(user::starts_with_windows());
    ui.set_name(cfg.appearance.name.clone().into());
    ui.set_hide_taskbar(cfg.shell.hide_taskbar);
    ui.set_reserve_top(cfg.shell.reserve_top);
    ui.set_orion_start(cfg.shell.orion_start);
    ui.set_peek_on_hover(cfg.shell.peek_on_hover);
    ui.set_tray_icons(cfg.shell.tray_icons);
    ui.set_show_memory(cfg.appearance.show_memory);
    ui.set_dnd(cfg.panel.do_not_disturb);
    ui.set_wallpaper_colors(cfg.appearance.wallpaper_colors);
    let accent = cfg.appearance.accent.to_lowercase();
    ui.set_accent(ACCENTS.iter().position(|a| *a == accent).map(|i| i as i32).unwrap_or(-1));
    ui.set_tiles(cfg.panel.layout == "tiles");
    ui.set_show_media(cfg.panel.show_media);
    ui.set_show_stash(cfg.panel.show_stash);
    ui.set_show_todo(cfg.panel.show_todo);
    ui.set_show_notifs(cfg.panel.show_notifs);
    ui.set_show_cal(cfg.panel.show_calendar);
    ui.set_town(cfg.weather.town.clone().into());
    ui.set_fahrenheit(cfg.weather.units == "fahrenheit");
    ui.set_timer_presets(presets_text(&cfg.panel.timer_presets).into());
    ui.set_focus_presets(presets_text(&cfg.panel.focus_presets).into());
    ui.set_engine(ENGINES.iter().position(|e| *e == cfg.search.engine).unwrap_or(0) as i32);
    ui.set_links(links_model(cfg));
    ui.set_game_mode(cfg.game_mode.enabled);
    ui.set_game_exes(cfg.game_mode.exe_names.join(", ").into());
}

fn read(ui: &SettingsWindow, old: &Config) -> Config {
    let mut c = old.clone();
    c.appearance.name = ui.get_name().trim().to_string();
    c.shell.hide_taskbar = ui.get_hide_taskbar();
    c.shell.reserve_top = ui.get_reserve_top();
    c.shell.orion_start = ui.get_orion_start();
    c.shell.peek_on_hover = ui.get_peek_on_hover();
    c.shell.tray_icons = ui.get_tray_icons();
    c.appearance.show_memory = ui.get_show_memory();
    c.panel.do_not_disturb = ui.get_dnd();
    c.appearance.wallpaper_colors = ui.get_wallpaper_colors();
    if let Some(a) = usize::try_from(ui.get_accent()).ok().and_then(|i| ACCENTS.get(i)) {
        c.appearance.accent = a.to_string();
    }
    c.panel.layout = if ui.get_tiles() { "tiles" } else { "list" }.into();
    c.panel.show_media = ui.get_show_media();
    c.panel.show_stash = ui.get_show_stash();
    c.panel.show_todo = ui.get_show_todo();
    c.panel.show_notifs = ui.get_show_notifs();
    c.panel.show_calendar = ui.get_show_cal();
    c.weather.town = ui.get_town().trim().to_string();
    c.weather.units = if ui.get_fahrenheit() { "fahrenheit" } else { "celsius" }.into();
    c.panel.timer_presets = parse_presets(&ui.get_timer_presets(), &old.panel.timer_presets);
    c.panel.focus_presets = parse_presets(&ui.get_focus_presets(), &old.panel.focus_presets);
    c.search.engine = ENGINES.get(ui.get_engine().max(0) as usize).unwrap_or(&"google").to_string();
    c.game_mode.enabled = ui.get_game_mode();
    c.game_mode.exe_names = ui
        .get_game_exes()
        .split([',', ';', '\n'])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    c
}

/// Open the settings window (or bring it forward), on `page`.
pub(super) fn open(app: &mut App, page: i32) {
    if app.settings.is_none() {
        let Ok(ui) = SettingsWindow::new() else { return };
        let me = ME.with(|m| m.borrow().clone());

        let w = me.clone();
        let s = ui.as_weak();
        ui.on_changed(move || {
            let Some(s) = s.upgrade() else { return };
            with_app(&w, |app| {
                let want = s.get_start_with_windows();
                if want != user::starts_with_windows() && !user::set_starts_with_windows(want) {
                    s.set_start_with_windows(!want);
                }
                let new = read(&s, &app.cfg);
                // the boxes show what was understood
                s.set_timer_presets(presets_text(&new.panel.timer_presets).into());
                s.set_focus_presets(presets_text(&new.panel.focus_presets).into());
                if new != app.cfg {
                    apply_new_config(app, new);
                    save_config(app);
                }
            });
        });
        let w = me.clone();
        let s = ui.as_weak();
        ui.on_link_add(move |key, name, url| {
            let Some(s) = s.upgrade() else { return };
            with_app(&w, |app| {
                let key = key.trim().trim_end_matches(':').to_lowercase();
                let mut url = url.trim().to_string();
                if key.is_empty() || url.is_empty() {
                    return;
                }
                if !url.contains("://") {
                    url = format!("https://{url}");
                }
                if !url.contains("{q}") {
                    url.push_str(if url.contains('?') { "&q={q}" } else { "?q={q}" });
                }
                let name = if name.trim().is_empty() { key.clone() } else { name.trim().to_string() };
                app.cfg.search.quick_links.retain(|l| l.key != key);
                app.cfg.search.quick_links.push(config::QuickLink { key, name, url });
                save_config(app);
                s.set_links(links_model(&app.cfg));
            });
        });
        let w = me.clone();
        let s = ui.as_weak();
        ui.on_link_remove(move |i| {
            let Some(s) = s.upgrade() else { return };
            with_app(&w, |app| {
                let i = i as usize;
                if i < app.cfg.search.quick_links.len() {
                    app.cfg.search.quick_links.remove(i);
                    save_config(app);
                    s.set_links(links_model(&app.cfg));
                }
            });
        });
        let w = me.clone();
        let s = ui.as_weak();
        ui.on_cal_add(move |url| {
            let Some(s) = s.upgrade() else { return };
            with_app(&w, |app| {
                let url = url.trim().to_string();
                let ok = url.starts_with("https://") || url.starts_with("webcal://") || url.starts_with("http://");
                if !ok || app.cfg.calendar.links.contains(&url) {
                    return;
                }
                let mut new = app.cfg.clone();
                new.calendar.links.push(url);
                apply_new_config(app, new);
                save_config(app);
                s.set_calendars(calendars_model(&app.cfg));
            });
        });
        let w = me.clone();
        let s = ui.as_weak();
        ui.on_cal_remove(move |i| {
            let Some(s) = s.upgrade() else { return };
            with_app(&w, |app| {
                let i = i as usize;
                if i < app.cfg.calendar.links.len() {
                    let mut new = app.cfg.clone();
                    new.calendar.links.remove(i);
                    apply_new_config(app, new);
                    save_config(app);
                    s.set_calendars(calendars_model(&app.cfg));
                }
            });
        });
        ui.on_open_config(|| {
            user::open("notepad.exe", Some(&format!("\"{}\"", config::config_path().display())));
        });
        ui.on_open_logs(|| {
            user::open(&orion_platform::state::log_dir().display().to_string(), None);
        });
        app.settings = Some(ui);
    }
    let Some(ui) = app.settings.as_ref() else { return };
    fill(ui, &app.cfg);
    if page >= 0 {
        ui.set_page(page);
    }
    let _ = ui.show();
    // Bring it in front of whatever has the keyboard.
    ui.window().with_winit_window(|w| w.focus_window());
}

/// Show a config that changed on disk.
pub(super) fn refresh(ui: &SettingsWindow, cfg: &Config) {
    fill(ui, cfg);
}

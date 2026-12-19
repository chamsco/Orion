//! The settings window. Every control saves at once: the window's
//! properties are read back into a new `Config`, which is saved and applied
//! the same way as a hand edit of the file.
use super::*;

/// Keep in step with `accents` in settings.slint.
const ACCENTS: [&str; 7] = ["#8ab4ff", "#c4a1ff", "#ff9ec7", "#ff9f6e", "#f5d76e", "#7ee0a1", "#6fd6e8"];
const APPS_MAX: [u32; 5] = [6, 8, 10, 14, 0];
/// Words that find each page, in page order (General, Islands, Appearance,
/// Home panel, Search, Games, About, Notifications, Privacy, Shortcuts).
const PAGE_NAMES: [&str; 14] = ["general", "islands", "appearance", "home panel", "search", "games", "about", "notifications", "privacy", "shortcuts", "ai chat", "widgets", "sound and music", "windows"];
const PAGE_WORDS: [&str; 14] = [
    "general start windows sign in name greeting help restore defaults reset replay start-up startup animation",
    "islands magnify zoom still icons peek hover background tray icons memory ram wallpaper pill apps shown recent quick slow delay",
    "appearance colours colors wallpaper accent theme tint clock hours 12 24 seconds time spacing gap space animation start-up startup",
    "home panel week sunday monday first day layout list tiles sections now playing music stash to-do todo notifications calendar ical weather town units celsius fahrenheit timer focus presets",
    "search web google duckduckgo bing brave quick links",
    "games game mode anti-cheat vanguard valorant full-screen",
    "about version update updates upgrade new check restart settings file config logs",
    "notifications do not disturb dnd quiet alerts screenshot download how long seconds",
    "privacy online data weather calendar ical updates github search stash clear",
    "shortcuts keys keyboard windows key win alt tab esc escape right-click hover click drag volume",
    "ai chat claude chatgpt anthropic openai api key gpt assistant",
    "widgets teleprompter prompter script read speech voice pills gallery processor cpu clocks crypto coins news",
    "sound music volume pop-up osd keys hide lyrics synced lrclib now playing media song follow along word",
    "windows taskbar hide replace reserve maximised orion start key win alt tab switcher",
];
const ALERT_SECS: [u32; 4] = [3, 5, 8, 12];
const HEADS_UP: [u32; 5] = [0, 5, 15, 30, 60];
const PAGE_LABELS: [&str; 14] = ["General", "Islands", "Appearance", "Home panel", "Search", "Games", "About", "Notifications", "Privacy", "Shortcuts", "AI chat", "Widgets", "Sound and music", "Windows"];

/// Every setting row, read from the settings UI itself so the index never
/// falls behind it: (title, help, page).
fn setting_rows() -> &'static [(String, String, usize)] {
    static ROWS: std::sync::OnceLock<Vec<(String, String, usize)>> = std::sync::OnceLock::new();
    ROWS.get_or_init(|| {
        let src = include_str!("../../ui/settings.slint");
        let quoted = |l: &str, key: &str| -> Option<String> {
            let rest = l.trim().strip_prefix(key)?.trim();
            let rest = rest.strip_prefix('"')?;
            let end = rest.find("\";")?;
            Some(rest[..end].to_string())
        };
        let mut out = Vec::new();
        let mut page: Option<usize> = None;
        let mut pending: Option<String> = None;
        for l in src.lines() {
            let t = l.trim();
            if let Some(n) = t.strip_prefix("if root.page == ").and_then(|r| r.split(':').next()).and_then(|n| n.trim().parse::<usize>().ok()) {
                page = Some(n);
                continue;
            }
            let Some(p) = page else { continue };
            if t.starts_with("Row {") {
                pending = None;
            }
            if let Some(title) = quoted(t, "title:") {
                if let Some(prev) = pending.take() {
                    out.push((prev, String::new(), p));
                }
                pending = Some(title);
            } else if let Some(help) = quoted(t, "help:") {
                if let Some(title) = pending.take() {
                    out.push((title, help, p));
                }
            }
        }
        if let (Some(t), Some(p)) = (pending, page) {
            out.push((t, String::new(), p));
        }
        out
    })
}

fn usage_state(ui: &SettingsWindow) {
    let on = orion_platform::claude_usage::connected();
    ui.set_usage_connected(on);
    let has = orion_platform::claude_usage::load().is_some();
    ui.set_usage_status(
        match (on, has) {
            (true, true) => "Connected. Claude Code reports after each reply; your own status line, if you had one, still shows.",
            (true, false) => "Connected. The numbers appear after your next message in Claude Code (Pro, Max or Ultra plans).",
            (false, _) => "Orion becomes Claude Code's status line to read your limits; it runs the one you had, so Claude Code looks the same.",
        }
        .into(),
    );
}

/// Settings matching what was typed, best first: title start, title, help.
fn find_hits(q: &str) -> Vec<FindHit> {
    if q.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(u8, &(String, String, usize))> = setting_rows()
        .iter()
        .filter_map(|r| {
            let (t, h) = (r.0.to_lowercase(), r.1.to_lowercase());
            let s = if t.starts_with(q) {
                0
            } else if t.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q)) {
                1
            } else if t.contains(q) {
                2
            } else if h.contains(q) || PAGE_WORDS[r.2.min(13)].split(' ').any(|w| w == q) && h.is_empty() {
                3
            } else {
                return None;
            };
            Some((s, r))
        })
        .collect();
    scored.sort_by_key(|(s, _)| *s);
    scored
        .into_iter()
        .take(7)
        .map(|(_, r)| FindHit { title: r.0.clone().into(), page: PAGE_LABELS[r.2.min(13)].into(), i: r.2 as i32 })
        .collect()
}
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
    ui.set_auto_hide(cfg.shell.auto_hide);
    ui.set_dock_bottom(cfg.shell.dock_bottom);
    ui.set_orion_start(cfg.shell.orion_start);
    ui.set_alt_tab(cfg.shell.alt_tab);
    ui.set_admin_helper(cfg.shell.admin_helper);
    ui.set_helper_status(helper_status().into());
    ui.set_auto_update(cfg.shell.auto_update);
    ui.set_lyrics(cfg.panel.lyrics);
    ui.set_lyrics_follow(cfg.panel.lyrics_follow);
    ui.set_has_anthropic(keys::has("anthropic"));
    ui.set_has_openai(keys::has("openai"));
    let a = &cfg.appearance;
    ui.set_clock_hours(match a.clock_hours.as_str() { "12" => 1, "24" => 2, _ => 0 });
    ui.set_clock_seconds(a.clock_seconds);
    ui.set_spacing(match a.spacing.as_str() { "tight" => 0, "roomy" => 2, _ => 1 });
    ui.set_startup_animation(a.startup_animation);
    ui.set_magnify(a.magnify);
    ui.set_peek_speed(match a.peek_speed.as_str() { "quick" => 0, "relaxed" => 2, _ => 1 });
    ui.set_stash_alerts(cfg.panel.stash_alerts);
    ui.set_alert_secs(ALERT_SECS.iter().position(|&x| x == cfg.panel.alert_seconds).unwrap_or(1) as i32);
    ui.set_peek_on_hover(cfg.shell.peek_on_hover);
    ui.set_tray_icons(cfg.shell.tray_icons);
    ui.set_hide_volume_osd(cfg.shell.hide_volume_osd);
    ui.set_show_memory(cfg.appearance.show_memory);
    ui.set_dnd(cfg.panel.do_not_disturb);
    ui.set_show_wallpaper(cfg.appearance.show_wallpaper);
    let m = cfg.apps.max_shown;
    ui.set_apps_max(APPS_MAX.iter().position(|&x| x == m).unwrap_or(if m == 0 { 4 } else { 2 }) as i32);
    ui.set_wallpaper_colors(cfg.appearance.wallpaper_colors);
    let a = &cfg.appearance;
    ui.set_size(match a.size.as_str() { "small" => 0, "large" => 2, "larger" => 3, _ => 1 });
    ui.set_theme_mode(match a.theme.as_str() { "light" => 1, "auto" => 2, _ => 0 });
    ui.set_wp_tint(if !a.wallpaper_colors { 0 } else if a.tint == "rich" { 2 } else { 1 });
    ui.set_glass(a.frosted);
    ui.set_liquid(a.liquid);
    ui.set_prompter_lang(match cfg.widgets.prompter_language.as_str() { "en-US" => 1, "fr-FR" => 2, _ => 0 });
    ui.set_prompter_hotkeys(cfg.widgets.prompter_hotkeys);
    ui.set_w_usage(cfg.widgets.claude_usage);
    ui.set_w_sample(cfg.widgets.sample);
    usage_state(ui);
    ui.set_glass_bar(if a.island_color == "main" { 0 } else { 1 });
    let accent = cfg.appearance.accent.to_lowercase();
    ui.set_accent(ACCENTS.iter().position(|a| *a == accent).map(|i| i as i32).unwrap_or(-1));
    ui.set_tiles(cfg.panel.layout == "tiles");
    ui.set_show_media(cfg.panel.show_media);
    ui.set_show_stash(cfg.panel.show_stash);
    ui.set_show_todo(cfg.panel.show_todo);
    ui.set_show_notifs(cfg.panel.show_notifs);
    ui.set_show_cal(cfg.panel.show_calendar);
    ui.set_sunday_first(cfg.calendar.sunday_first);
    ui.set_heads_up(HEADS_UP.iter().position(|&m| m == cfg.calendar.heads_up).unwrap_or(3) as i32);
    ui.set_town(cfg.weather.town.clone().into());
    ui.set_ai_provider(if cfg.ai.provider == "chatgpt" { 1 } else { 0 });
    ui.set_claude_model(cfg.ai.claude_model.clone().into());
    ui.set_openai_model(cfg.ai.openai_model.clone().into());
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
    c.shell.auto_hide = ui.get_auto_hide();
    c.shell.dock_bottom = ui.get_dock_bottom();
    c.shell.orion_start = ui.get_orion_start();
    c.shell.alt_tab = ui.get_alt_tab();
    c.shell.admin_helper = ui.get_admin_helper();
    c.shell.auto_update = ui.get_auto_update();
    c.panel.lyrics = ui.get_lyrics();
    c.panel.lyrics_follow = ui.get_lyrics_follow();
    c.appearance.clock_hours = ["auto", "12", "24"][ui.get_clock_hours().clamp(0, 2) as usize].into();
    c.appearance.clock_seconds = ui.get_clock_seconds();
    c.appearance.spacing = ["tight", "normal", "roomy"][ui.get_spacing().clamp(0, 2) as usize].into();
    c.appearance.startup_animation = ui.get_startup_animation();
    c.appearance.magnify = ui.get_magnify();
    c.appearance.peek_speed = ["quick", "normal", "relaxed"][ui.get_peek_speed().clamp(0, 2) as usize].into();
    c.panel.stash_alerts = ui.get_stash_alerts();
    c.panel.alert_seconds = ALERT_SECS[ui.get_alert_secs().clamp(0, 3) as usize];
    c.shell.peek_on_hover = ui.get_peek_on_hover();
    c.shell.tray_icons = ui.get_tray_icons();
    c.shell.hide_volume_osd = ui.get_hide_volume_osd();
    c.appearance.show_memory = ui.get_show_memory();
    c.panel.do_not_disturb = ui.get_dnd();
    c.appearance.show_wallpaper = ui.get_show_wallpaper();
    c.apps.max_shown = APPS_MAX.get(ui.get_apps_max().max(0) as usize).copied().unwrap_or(10);
    c.appearance.wallpaper_colors = ui.get_wallpaper_colors();
    c.appearance.size = ["small", "normal", "large", "larger"][ui.get_size().clamp(0, 3) as usize].into();
    c.appearance.theme = ["dark", "light", "auto"][ui.get_theme_mode().clamp(0, 2) as usize].into();
    if ui.get_wp_tint() != 0 {
        c.appearance.tint = if ui.get_wp_tint() == 2 { "rich" } else { "subtle" }.into();
    }
    c.appearance.frosted = ui.get_glass();
    c.appearance.liquid = ui.get_liquid();
    c.widgets.prompter_language = ["", "en-US", "fr-FR"][ui.get_prompter_lang().clamp(0, 2) as usize].into();
    c.widgets.prompter_hotkeys = ui.get_prompter_hotkeys();
    c.widgets.claude_usage = ui.get_w_usage();
    c.widgets.sample = ui.get_w_sample();
    c.appearance.island_color = if ui.get_glass_bar() == 0 { "main".into() } else { "behind".into() };
    if let Some(a) = usize::try_from(ui.get_accent()).ok().and_then(|i| ACCENTS.get(i)) {
        c.appearance.accent = a.to_string();
    }
    c.panel.layout = if ui.get_tiles() { "tiles" } else { "list" }.into();
    c.panel.show_media = ui.get_show_media();
    c.panel.show_stash = ui.get_show_stash();
    c.panel.show_todo = ui.get_show_todo();
    c.panel.show_notifs = ui.get_show_notifs();
    c.panel.show_calendar = ui.get_show_cal();
    c.calendar.sunday_first = ui.get_sunday_first();
    c.calendar.heads_up = HEADS_UP[ui.get_heads_up().clamp(0, 4) as usize];
    c.weather.town = ui.get_town().trim().to_string();
    c.ai.provider = if ui.get_ai_provider() == 1 { "chatgpt" } else { "claude" }.into();
    let m = ui.get_claude_model().trim().to_string();
    c.ai.claude_model = if m.is_empty() { config::AiConfig::default().claude_model } else { m };
    let m = ui.get_openai_model().trim().to_string();
    c.ai.openai_model = if m.is_empty() { config::AiConfig::default().openai_model } else { m };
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
/// Open the settings. If the pill is open or showing a peek, it first
/// tucks back into its resting shape, then the card grows out of it.
pub(super) fn open(app: &mut App, page: i32) {
    let busy = app.bars.iter().any(|b| b.ui.get_pill_open() || b.ui.get_peek() || b.ui.get_start_open());
    if busy && !is_open(app) {
        for b in &app.bars {
            b.ui.set_pill_open(false);
            if b.ui.get_start_open() {
                b.ui.invoke_close_start();
            }
        }
        let w = ME.with(|m| m.borrow().clone());
        slint::Timer::single_shot(std::time::Duration::from_millis(330), move || {
            with_app(&w, |app| open_now(app, page));
        });
        return;
    }
    open_now(app, page);
}

fn open_now(app: &mut App, page: i32) {
    // one card hangs from the pill at a time
    if chat::is_open(app) {
        if let Some(c) = app.chat.ui.as_ref() {
            let _ = c.hide();
        }
    }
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
        let w = me.clone();
        ui.on_update_check(move || {
            with_app(&w, |app| {
                let _ = app.upd_tx.send(());
            });
        });
        let s = ui.as_weak();
        let w = me.clone();
        ui.on_key_set(move |service, key| {
            let Some(s) = s.upgrade() else { return };
            if !keys::set(&service, &key) {
                tracing::warn!("could not save the {service} key");
            }
            s.set_has_anthropic(keys::has("anthropic"));
            s.set_has_openai(keys::has("openai"));
            with_app(&w, |app| {
                let ready = keys::has("anthropic") || keys::has("openai");
                for b in &app.bars {
                    b.ui.set_ai_ready(ready);
                }
            });
        });
        let s = ui.as_weak();
        let w = me.clone();
        ui.on_restore_defaults(move || {
            let Some(s) = s.upgrade() else { return };
            with_app(&w, |app| {
                let mut new = Config::default();
                // what you made, not settings: keep it
                new.calendar.links = app.cfg.calendar.links.clone();
                new.appearance.wallpapers = app.cfg.appearance.wallpapers.clone();
                new.apps.pinned = app.cfg.apps.pinned.clone();
                apply_new_config(app, new);
                save_config(app);
                fill(&s, &app.cfg);
            });
        });
        let w = me.clone();
        ui.on_replay_startup(move || {
            with_app(&w, |app| {
                close(app);
                for b in &app.bars {
                    b.ui.invoke_replay_startup();
                }
            });
        });
        let w = me.clone();
        let wp = me.clone();
        ui.on_open_prompter(move || {
            with_app(&wp, |app| prompter::open(app));
        });
        ui.on_stash_clear(move || {
            with_app(&w, |app| app.stash.send(stash::Command::Clear));
        });
        let w = me.clone();
        ui.on_update_restart(move || {
            with_app(&w, |app| restart_into_update(app));
        });
        ui.on_open_config(|| {
            user::open("notepad.exe", Some(&format!("\"{}\"", config::config_path().display())));
        });
        ui.on_open_logs(|| {
            user::open(&orion_platform::state::log_dir().display().to_string(), None);
        });
        ui.on_find(|q| {
            let q = q.trim().to_lowercase();
            ME.with(|m| {
                let w = m.borrow().clone();
                with_app(&w, |app| {
                    let Some(s) = app.settings.as_ref() else { return };
                    let hits: Vec<bool> = PAGE_WORDS.iter().zip(PAGE_NAMES).map(|(w, n)| q.is_empty() || w.contains(&q) || n.contains(&q)).collect();
                    let found = find_hits(&q);
                    if found.is_empty() && !q.is_empty() {
                        if let Some(i) = hits.iter().position(|&h| h) {
                            s.set_page(i as i32);
                        }
                    }
                    s.set_hits(slint::ModelRc::new(slint::VecModel::from(found)));
                    s.set_page_match(slint::ModelRc::new(slint::VecModel::from(hits)));
                });
            });
        });
        ui.on_helper_install(|| {
            // the copy that ships next to orion.exe installs itself
            let exe = std::env::current_exe().ok().map(|p| p.with_file_name("orion-helper.exe"));
            match exe {
                Some(p) if p.is_file() => helper::install_with_prompt(&p.display().to_string()),
                _ => tracing::warn!("orion-helper.exe is missing next to orion.exe"),
            }
        });
        ui.on_helper_remove(|| {
            if helper::connected() {
                helper::ask_uninstall();
            } else if helper::is_installed() {
                user::open_as_admin(&helper::installed_path().display().to_string(), "--uninstall");
            }
        });
        let s2 = ui.as_weak();
        ui.on_usage_connect(move |on| {
            let Some(s) = s2.upgrade() else { return };
            let guard = std::env::current_exe().ok().map(|p| p.with_file_name("orion-guard.exe"));
            let r = if on {
                match guard {
                    Some(g) if g.is_file() => orion_platform::claude_usage::connect(&g),
                    _ => Err("orion-guard.exe is missing next to orion.exe.".into()),
                }
            } else {
                orion_platform::claude_usage::disconnect()
            };
            usage_state(&s);
            if let Err(e) = r {
                s.set_usage_status(e.into());
            }
        });
        ui.on_feedback(|kind, text, info| {
            let kind = ["Bug", "Idea", "Other"][kind.clamp(0, 2) as usize];
            let text = text.trim().to_string();
            let first = text.lines().next().unwrap_or("").chars().take(70).collect::<String>();
            let title = if first.is_empty() { kind.to_string() } else { format!("[{kind}] {first}") };
            let mut body = text.clone();
            if info {
                body.push_str(&format!("\n\n---\nOrion {} · {}", env!("CARGO_PKG_VERSION"), user::windows_version()));
            }
            let label = match kind { "Bug" => "bug", "Idea" => "enhancement", _ => "" };
            let mut url = format!("https://github.com/chamsco/orion/issues/new?title={}&body={}", user::url_encode(&title), user::url_encode(&body));
            if !label.is_empty() {
                url.push_str(&format!("&labels={label}"));
            }
            // keep the link a sensible length for the browser
            if url.len() > 7000 {
                url.truncate(7000);
                // never cut a %XX code in half
                if let Some(p) = url[url.len() - 2..].find('%') {
                    url.truncate(url.len() - 2 + p);
                }
            }
            user::open(&url, None);
        });
        let w = me.clone();
        ui.on_closed(move || {
            with_app(&w, |app| close_now(app));
        });
        let w = me.clone();
        ui.on_open_chat(move || with_app(&w, |app| chat::open(app)));
        let w = me.clone();
        ui.on_clear_chat(move || {
            with_app(&w, |app| {
                // forget every saved chat
                app.chat.turns.clear();
                app.chat.chats.clear();
                app.chat.cur = None;
                app.chat.waiting = None;
                app.chat.loaded = true;
                orion_platform::win::ai::save_all(&[]);
            })
        });
        app.settings = Some(ui);
    }
    // the pill stays closed while the settings hang from it
    for b in &app.bars {
        b.ui.set_pill_open(false);
        b.ui.set_settings_open(true);
    }
    let Some(ui) = app.settings.as_ref() else { return };
    fill(ui, &app.cfg);
    {
        let u = app.upd.lock().unwrap();
        ui.set_update_status(u.status.clone().into());
        ui.set_update_ready(u.ready.is_some());
        ui.set_update_busy(u.busy);
    }
    theme(ui, app);
    if page >= 0 {
        ui.set_page(page);
    }
    place(app);
    let Some(ui) = app.settings.as_ref() else { return };
    ui.set_shown(true);
    let _ = ui.show();
    // Above every app, and in front of whatever has the keyboard.
    ui.window().with_winit_window(|w| w.focus_window());
    if let Some(h) = window_hwnd(ui.window()) {
        overlay::float_on_top(h);
    }
}

pub(super) fn theme(ui: &SettingsWindow, app: &App) {
    let t = &app.theme;
    ui.global::<Ink>().set_light(app.light);
    let g = ui.global::<SetTheme>();
    g.set_top(color(opaque(t.island_top)));
    g.set_bottom(color(opaque(t.island_bottom)));
    g.set_mid(color(opaque(t.panel_mid)));
    g.set_panel(color(opaque(t.panel_bottom)));
    g.set_card(color(t.card));
    g.set_accent(color(t.accent));
    g.set_text(color(t.text));
    g.set_muted(color(t.muted));
    ui.set_greeting(app.texts.greeting.clone().into());
    ui.set_user_initial(app.texts.user_initial.clone().into());
    if let Some(b) = app.bars.first() {
        ui.set_has_user_picture(b.ui.get_has_user_picture());
        ui.set_user_picture(b.ui.get_user_picture());
    }
}

/// Put the window right under the pill of the first bar, and point the neck
/// at the pill. Called on open and every tick while open (the pill moves when
/// the apps change).
pub(super) fn place(app: &App) {
    let (Some(ui), Some(b)) = (app.settings.as_ref(), app.bars.first()) else { return };
    let bw = b.ui.window();
    let s = bw.scale_factor();
    let pos = bw.position();
    let bar_w = bw.size().width as f32 / s;
    let (pl, pw, pb) = (b.ui.get_pill_left(), b.ui.get_pill_width(), b.ui.get_pill_bottom());
    let w = 900.0f32;
    // centred on the pill, kept on the screen
    let x = (pl + pw / 2.0 - w / 2.0).clamp(8.0, (bar_w - w - 8.0).max(8.0));
    // a few px under the pill: the bar draws the liquid bridges to it. Docked
    // at the bottom, the window sits above the bar instead, with a plain gap.
    let y = if b.docked {
        let wh = ui.window().size().height as f32 / ui.window().scale_factor().max(0.1);
        let bar_h = bw.size().height as f32 / s;
        (bar_h - pb) - 14.0 - wh
    } else {
        pb + 9.0
    };
    for bar in &app.bars {
        bar.ui.set_set_x(x);
        bar.ui.set_set_y(y);
        bar.ui.set_set_w(w);
    }
    // stay in front of every app (the window can be re-created on show)
    if let Some(h) = window_hwnd(ui.window()) {
        if !overlay::is_topmost(h) {
            overlay::float_on_top(h);
        }
    }
    ui.set_neck_x(pl - x);
    ui.set_neck_w(if b.docked { 0.0 } else { pw });
    let p = slint::PhysicalPosition::new(pos.x + (x * s) as i32, pos.y + (y * s) as i32);
    if ui.window().position() != p {
        ui.window().set_position(p);
    }
}

/// Start folding the card back into the pill; `closed` hides the window.
pub(super) fn close(app: &App) {
    if let Some(ui) = app.settings.as_ref() {
        ui.set_shown(false);
    }
}

fn close_now(app: &mut App) {
    if let Some(ui) = app.settings.as_ref() {
        let _ = ui.hide();
    }
    if !chat::is_open(app) {
        for b in &app.bars {
            b.ui.set_settings_open(false);
        }
    }
}

pub(super) fn is_open(app: &App) -> bool {
    app.settings.as_ref().is_some_and(|u| u.window().is_visible())
}

/// Show a config that changed on disk.
pub(super) fn refresh(ui: &SettingsWindow, cfg: &Config) {
    fill(ui, cfg);
}

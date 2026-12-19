//! orion-preview <background.png> <out-dir>
//! Renders the bar over a background screenshot in a series of scenes
//! (idle, app hover at both ends, peek, panel, timer, menus) so the look and
//! the motion can be checked without Windows.
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Image, LogicalPosition, Model, Rgba8Pixel, SharedPixelBuffer, SharedString};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

slint::include_modules!();

struct P {
    window: Rc<MinimalSoftwareWindow>,
    t: Rc<Cell<Duration>>,
}
impl Platform for P {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.t.get()
    }
}

fn solid(w: u32, h: u32, c: [u8; 4]) -> Image {
    let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    for p in b.make_mut_slice() {
        *p = Rgba8Pixel { r: c[0], g: c[1], b: c[2], a: c[3] };
    }
    Image::from_rgba8(b)
}

fn mi(id: &str, label: &str, icon: &str, header: bool, danger: bool, checked: bool) -> MenuItem {
    MenuItem { id: id.into(), label: label.into(), icon: icon.into(), header, danger, checked, image: Default::default(), has_image: false }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bg = image::open(&args[1]).unwrap().to_rgba8();
    let out = std::path::PathBuf::from(&args[2]);
    let only: Option<String> = args.get(3).cloned();
    std::fs::create_dir_all(&out).unwrap();
    let (w, h) = (bg.width(), 560u32.min(bg.height()));

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let t = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(P { window: window.clone(), t: t.clone() })).unwrap();
    window.set_size(slint::PhysicalSize::new(w, h));

    let ui = BarWindow::new().unwrap();
    if std::env::var_os("DOCK").is_some() {
        ui.global::<Dock>().set_flip(true);
    }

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
    let colors: [[u8; 4]; 10] = [
        [90, 90, 96, 255], [30, 30, 30, 255], [80, 20, 30, 255], [220, 200, 40, 255], [200, 200, 210, 255],
        [170, 150, 200, 255], [60, 140, 220, 255], [40, 40, 40, 255], [40, 110, 210, 255], [235, 180, 60, 255],
    ];
    let names = ["Bb", "Bloodborne", "Buzz", "Capy", "Cauldron", "Chatterino7", "Cursor", "Discord", "File Explorer", "FL Studio 2026"];
    let apps: Vec<AppItem> = colors
        .iter()
        .zip(names)
        .map(|(c, n)| AppItem {
            icon: solid(20, 20, *c),
            has_icon: true,
            title: n.into(),
            running: true,
            active: n == "Cursor",
            windows: match n {
                "File Explorer" => 2,
                "Bb" | "Capy" | "Cauldron" => 0,
                _ => 1,
            },
            more: false,
        })
        .collect();
    let mut apps = apps;
    apps.push(AppItem { more: true, title: "More apps".into(), ..Default::default() });
    let n_apps = apps.len();
    ui.set_apps(slint::ModelRc::new(slint::VecModel::from(apps)));
    ui.set_has_media(true);
    ui.set_media_title("Red Bull Home Ground WATCH PARTY".into());
    ui.set_media_artist("Zikzlol".into());
    ui.set_media_elapsed("157:32".into());
    ui.set_playing(true);
    ui.set_sound_live(true);
    ui.set_sound_level(0.5);
    ui.set_progress(0.4);
    ui.set_has_artwork(true);
    ui.set_artwork(solid(64, 64, [170, 60, 60, 255]));
    {
        let mut px = Vec::new();
        for y in 0..10u32 {
            for x in 0..10u32 {
                px.extend_from_slice(&[(120 + x * 12) as u8, (40 + y * 10) as u8, (90 + (9 - x) * 10) as u8, 255]);
            }
        }
        ui.set_artwork_soft(Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&px, 10, 10)));
    }
    ui.set_greeting("Good evening, Chamy".into());
    ui.set_has_weather(true);
    ui.set_weather_temp("11°".into());
    ui.set_weather_sky(2);
    ui.set_peek_kind(0);
    ui.set_peek_title("Red Bull Home Ground WATCH PARTY".into());
    ui.set_peek_body("Zikzlol".into());
    let notifs = vec![
        NotifItem {
            app: "Snipping Tool".into(),
            title: "Screenshot saved".into(),
            body: "Screenshot 2026-12-10 224102.png".into(),
            ago: "now".into(),
            logo: Image::default(),
            has_logo: false,
        },
        NotifItem {
            app: "Snipping Tool".into(),
            title: "Screenshot saved".into(),
            body: "Screenshot 2026-12-10 224042.png".into(),
            ago: "1 min".into(),
            logo: Image::default(),
            has_logo: false,
        },
        NotifItem {
            app: "Discord".into(),
            title: "Léo".into(),
            body: "ranked at 22:30?".into(),
            ago: "5 min".into(),
            logo: Image::default(),
            has_logo: false,
        },
    ];
    ui.set_notifs_top(slint::ModelRc::new(slint::VecModel::from(notifs.iter().take(3).cloned().collect::<Vec<_>>())));
    ui.set_notifs(slint::ModelRc::new(slint::VecModel::from(notifs)));
    {
        let u = ui.as_weak();
        ui.on_menu_request(move |target: SharedString, _i, x, y| {
            let ui = u.unwrap();
            let items = match target.as_str() {
                "pill" => vec![
                    mi("settings", "Orion settings", "settings", false, false, false),
                    mi("dnd", "Do not disturb", "moon", false, false, true),
                    mi("passthrough", "Hide for 8 seconds", "eye-off", false, false, false),
                    mi("taskbar", "Show Windows taskbar", "taskbar", false, false, false),
                    mi("quit", "Quit Orion", "power", false, true, false),
                ],
                "status" => vec![
                    mi("", "Date & time", "clock", true, false, false),
                    mi("datetime", "Date and time settings", "calendar", false, false, false),
                    mi("weather-town", "Change weather town…", "cloud", false, false, false),
                    mi("sound", "Sound settings", "volume", false, false, false),
                ],
                "start" => vec![
                    mi("", "Start", "taskbar", true, false, false),
                    mi("win-start", "Windows Start menu", "taskbar", false, false, false),
                    mi("orion-start", "Use Orion's Start", "grid", false, false, true),
                    mi("win-settings", "Settings", "settings", false, false, false),
                    mi("taskmgr", "Task Manager", "activity", false, false, false),
                    mi("explorer", "File Explorer", "folder", false, false, false),
                ],
                "app" => vec![
                    mi("", "Capy", "window-plus", true, false, false),
                    mi("app-new", "New window", "window-plus", false, false, false),
                    mi("app-pin", "Pin to the bar", "pin", false, false, false),
                    mi("app-close", "Close window", "close", false, true, false),
                ],
                "wallpaper" => vec![
                    mi("", "Wallpaper", "image", true, false, false),
                    mi("wp-change", "Change wallpaper…", "image", false, false, false),
                    mi("wp-add", "Add your own…", "plus", false, false, false),
                    mi("wp-settings", "Personalisation settings", "settings", false, false, false),
                    mi("hide-wallpaper", "Remove from the bar", "eye-off", false, true, false),
                ],
                _ => vec![
                    mi("", "Memory", "chip", true, false, false),
                    mi("taskmgr", "Open Task Manager", "activity", false, false, false),
                    mi("hide-memory", "Remove from the bar", "eye-off", false, true, false),
                ],
            };
            ui.set_menu_items(slint::ModelRc::new(slint::VecModel::from(items)));
            ui.set_menu_x(x - 12.0);
            ui.set_menu_y((y + 10.0).max(46.0));
            ui.set_menu_open(true);
        });
    }
    ui.show().unwrap();

    let buf = Rc::new(RefCell::new(vec![PremultipliedRgbaColor::default(); (w * h) as usize]));
    let frame = Cell::new(0);
    let snap = |name: &str| {
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        let mut b = buf.borrow_mut();
        window.draw_if_needed(|r| {
            r.render(&mut b, w as usize);
        });
        let f = frame.get();
        frame.set(f + 1);
        if let Some(o) = &only {
            if !name.starts_with(o.as_str()) {
                return;
            }
        }
        let mut img = image::RgbaImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let s = b[(y * w + x) as usize];
                let p = bg.get_pixel(x, y);
                let a = s.alpha as u32;
                let mix = |src: u8, dst: u8| (src as u32 + dst as u32 * (255 - a) / 255).min(255) as u8;
                img.put_pixel(x, y, image::Rgba([mix(s.red, p[0]), mix(s.green, p[1]), mix(s.blue, p[2]), 255]));
            }
        }
        img.save(out.join(format!("{f:03}-{name}.png"))).unwrap();
    };
    let advance = |ms: u64| {
        // step like a real event loop so change handlers and kick timers run
        let mut left = ms;
        loop {
            let d = left.min(16);
            t.set(t.get() + Duration::from_millis(d));
            slint::platform::update_timers_and_animations();
            if left <= 16 { break; }
            left -= d;
        }
    };
    let at = |x: f32, y: f32| LogicalPosition::new(x, y);
    let move_to = |p: LogicalPosition| ui.window().dispatch_event(WindowEvent::PointerMoved { position: p });
    let click = |p: LogicalPosition, b: PointerEventButton| {
        ui.window().dispatch_event(WindowEvent::PointerMoved { position: p });
        ui.window().dispatch_event(WindowEvent::PointerPressed { position: p, button: b });
        ui.window().dispatch_event(WindowEvent::PointerReleased { position: p, button: b });
    };
    let leave = || ui.window().dispatch_event(WindowEvent::PointerExited);

    // start-up: the islands bubble out of the pill
    snap("boot-0");
    for ms in [150, 120, 120, 150, 200, 250, 300, 250, 300, 250, 120, 120, 120, 120, 120, 120, 120, 120, 140, 160, 200, 300, 500] {
        advance(ms);
        let n = format!("boot-{}", t.get().as_millis());
        snap(&n);
    }
    advance(1500);
    snap("idle");
    ui.set_quiet(true);
    advance(900);
    snap("idle-dnd");
    ui.set_quiet(false);
    advance(900);

    // v12: volume keys and a calendar heads-up in the pill
    ui.set_volume(0.42);
    ui.set_has_brightness(true);
    ui.set_brightness(0.7);
    ui.set_battery_sub("5 h 20 min left".into());
    ui.set_battery_text("84%".into());
    ui.set_battery_frac(0.84);
    ui.set_peek_kind(5);
    ui.set_peek_title("Volume 42%".into());
    ui.set_peek_body("".into());
    ui.set_notif_peek(true);
    advance(900);
    snap("volume-keys");
    ui.set_peek_kind(4);
    ui.set_peek_title("Design review".into());
    ui.set_peek_body("In 30 min · 18:30".into());
    advance(600);
    snap("heads-up");
    ui.set_notif_peek(false);
    ui.set_peek_kind(0);
    ui.set_peek_title("Red Bull Home Ground WATCH PARTY".into());
    ui.set_peek_body("Zikzlol".into());
    advance(900);

    let hits = ui.get_hit_rects();
    for r in hits.iter() {
        println!("hit x={:.0} y={:.0} w={:.0} h={:.0}", r.x, r.y, r.w, r.h);
    }
    let cell = |i: usize| {
        let apps_x = ui.get_hit_rects().row_data(3).unwrap().x;
        at(apps_x + 8.0 + i as f32 * 28.0 + 14.0, 8.0 + 15.0)
    };

    ui.set_sound_live(false);
    advance(300);
    snap("idle-silent");
    ui.set_sound_live(true);
    ui.set_lyric_a("Was so good, so good, so good".into());
    ui.set_lyric_prog(0.55);
    advance(700);
    snap("lyric-a");
    ui.set_lyric_a("Let me show you where ya went wrong".into());
    advance(120);
    snap("lyric-mid");
    ui.set_lyric_prog(0.2);
    advance(700);
    snap("lyric-b");
    ui.set_lyric_a("".into());
    advance(500);

    // app hover at the left end (Start), a middle app, and the right end
    for (tag, i) in [("start", 0usize), ("mid", 5), ("last", n_apps)] {
        move_to(cell(i));
        for k in 0..16 {
            advance(20);
            if k % 5 == 4 || k == 15 {
                snap(&format!("hover-{tag}-{k}"));
            }
        }
        leave();
        advance(500);
    }

    // pill hover: peek after a short rest
    let p = hits.row_data(2).unwrap();
    let pill_c = at(p.x + p.w / 2.0, 22.0);
    move_to(pill_c);
    for k in 0..20 {
        advance(25);
        if k % 4 == 3 {
            snap(&format!("peek-{k}"));
        }
    }
    leave();
    advance(600);

    // a notification arrives: peek without hover
    ui.set_peek_kind(1);
    ui.set_peek_title("Screenshot saved".into());
    ui.set_peek_body("Snipping Tool · Screenshot 2026-12-10 224102.png".into());
    ui.set_notif_peek(true);
    advance(500);
    snap("notifpeek");
    ui.set_notif_peek(false);
    ui.set_peek_kind(0);
    advance(600);

    // home panel lists
    ui.set_stash(slint::ModelRc::new(slint::VecModel::from(vec![
        StashItem { kind: 4, title: "482913".into(), sub: "Google".into(), image: Image::default(), has_image: false },
        StashItem { kind: 1, title: "Screenshot 2026-12-11 181624.png".into(), sub: "199 KB · Screenshot".into(), image: solid(84, 60, [120, 160, 220, 255]), has_image: true },
        StashItem { kind: 0, title: "https://github.com/chamsco/Orion/pull/1".into(), sub: "Copied".into(), image: Image::default(), has_image: false },
        StashItem { kind: 2, title: "orion-v4-win64.zip".into(), sub: "Downloads".into(), image: Image::default(), has_image: false },
        StashItem { kind: 3, title: "Package delivered".into(), sub: "Mail".into(), image: Image::default(), has_image: false },
    ])));
    ui.set_lyric_a("Was so good, so good, so good".into());
    ui.set_lyric_prog(0.6);
    ui.set_lyric_b("So good".into());
    ui.set_lyric_c("Let me show you where ya went wrong".into());
    ui.set_todos(slint::ModelRc::new(slint::VecModel::from(vec![
        TodoItem { text: "Test Orion v5 on both screens".into(), done: false },
        TodoItem { text: "Send the Alt+Tab recording".into(), done: false },
        TodoItem { text: "Buy milk".into(), done: true },
    ])));
    ui.set_todo_left(2);
    ui.set_cal_title("Décembre 2026".into());
    ui.set_cal_weekdays(slint::ModelRc::new(slint::VecModel::from(
        ["L", "M", "M", "J", "V", "S", "D"].iter().map(|s| SharedString::from(*s)).collect::<Vec<_>>(),
    )));
    // December 2026 starts on a Tuesday
    let days: Vec<CalDay> = (0..35)
        .map(|i: i32| {
            let d = i; // 0 = Mon 30 Nov
            let (day, in_month) = if d == 0 { (30, false) } else if d <= 31 { (d, true) } else { (d - 31, false) };
            CalDay { day, in_month, today: in_month && day == 11, has_event: in_month && [11, 14, 16, 18].contains(&day) }
        })
        .collect();
    ui.set_cal_days(slint::ModelRc::new(slint::VecModel::from(days)));
    let ag = |w: &str, t: &str, now: bool| AgendaItem { when: w.into(), title: t.into(), now, local: if now { 0 } else { -1 } };
    ui.set_agenda(slint::ModelRc::new(slint::VecModel::from(vec![
        ag("Now · 22:30", "Ranked with Léo", true),
        ag("Mon 09:30", "Stand-up, team", false),
        ag("Wed 14:00", "Dentist", false),
    ])));
    ui.set_has_calendars(true);
    ui.set_today_items(slint::ModelRc::new(slint::VecModel::from(vec![ag("Now · 22:30", "Ranked with Léo", true), ag("23:30", "Stream", false)])));
    ui.set_tray(slint::ModelRc::new(slint::VecModel::from(
        [7usize, 6, 3, 9, 1, 8, 4, 2].iter().map(|c| TrayItem { icon: solid(18, 18, colors[*c]), has_icon: true, tip: "Discord".into() }).collect::<Vec<_>>(),
    )));

    // rings on the closed pill: focus, timer, timer nearly done, timer done
    ui.set_focus_active(true);
    ui.set_focus_until("14:30".into());
    ui.set_focus_frac(0.3);
    advance(600);
    snap("ring-focus");
    ui.set_focus_active(false);
    ui.set_timer_active(true);
    ui.set_timer_text("16:12".into());
    ui.set_timer_frac(0.35);
    advance(600);
    snap("ring-timer");
    ui.set_timer_frac(0.93);
    ui.set_timer_text("1:44".into());
    advance(600);
    snap("ring-late");
    ui.set_timer_active(false);
    ui.set_timer_done(true);
    advance(600);
    snap("ring-done");
    ui.set_timer_done(false);
    advance(400);

    // hover: the pill reacts at once
    move_to(pill_c);
    advance(80);
    snap("pill-hot");
    leave();
    advance(600);

    // open the panel
    ui.set_focus_active(true);
    ui.set_focus_until("14:30".into());
    ui.set_focus_frac(0.15);
    click(pill_c, PointerEventButton::Left);
    for k in 0..24 {
        advance(20);
        if k % 4 == 3 || k == 23 {
            snap(&format!("open-{k}"));
        }
    }
    println!("panel h = {:?}", ui.get_hit_rects().row_data(2).map(|r| r.h));
    // scroll down the panel
    let p3 = ui.get_hit_rects().row_data(2).unwrap();
    let mid = at(p3.x + p3.w / 2.0, 300.0);
    move_to(mid);
    for _ in 0..6 {
        ui.window().dispatch_event(WindowEvent::PointerScrolled { position: mid, delta_x: 0.0, delta_y: -120.0 });
        advance(60);
    }
    advance(400);
    snap("open-scrolled");
    for _ in 0..12 {
        ui.window().dispatch_event(WindowEvent::PointerScrolled { position: mid, delta_x: 0.0, delta_y: 120.0 });
        advance(30);
    }
    advance(400);
    // timer view
    ui.set_timer_active(true);
    ui.set_timer_text("24:52".into());
    ui.set_timer_frac(0.35);
    ui.set_panel_view(1);
    advance(400);
    snap("open-timer");
    ui.set_panel_view(0);
    advance(200);
    snap("open-tiles-timer");
    // tiles layout
    ui.set_week_days(slint::ModelRc::new(slint::VecModel::from(
        (0..7).map(|i| CalDay { day: 7 + i, in_month: true, today: i == 4, has_event: i == 4 }).collect::<Vec<_>>(),
    )));
    ui.set_today_text("Friday, 11 December".into());
    ui.set_home_tiles(true);
    snap("warm-tiles");
    advance(1200);
    snap("open-tiles");
    println!("tiles h = {:?}", ui.get_hit_rects().row_data(2).map(|r| r.h));
    ui.set_panel_view(3);
    snap("warm-stash");
    advance(1200);
    snap("open-tiles-stash");
    // weather view
    ui.set_wx(WxNow {
        town: "Puteaux".into(), temp: "8°".into(), words: "Partly cloudy".into(), line: "Feels like 5°  ·  H 11°  L 4°".into(),
        sky: 1, day: false, wind: "7 km/h".into(), wind_sub: "N · gusts 21".into(), wind_deg: 0.0,
        humidity: "70%".into(), humidity_sub: "Dew point 3°".into(), uv: "0".into(), uv_sub: "Low".into(), uv_frac: 0.0,
        rain: "85%".into(), rain_sub: "0.5 mm expected".into(), visibility: "39 km".into(), visibility_sub: "Clear view".into(),
        pressure: "1021 hPa".into(), pressure_sub: "High, settled".into(), cloud: "96%".into(), cloud_sub: "Overcast".into(),
        sun: "08:34".into(), sun_sub: "Rises".into(), sun_frac: 0.0,
    });
    let hrs = [("Now", 8, 4), ("20h", 7, 1), ("22h", 5, 0), ("0h", 4, 0), ("2h", 3, 0), ("4h", 2, 0)];
    ui.set_wx_hours(slint::ModelRc::new(slint::VecModel::from(
        hrs.iter().map(|(l, t, k)| WxHour { label: (*l).into(), temp: format!("{t}°").into(), y: (*t - 2) as f32 / 6.0, sky: *k, day: false }).collect::<Vec<_>>(),
    )));
    let dys = [("Today", 4, 4, 11, 85), ("sam.", 4, 1, 9, 35), ("dim.", 4, 7, 12, 48), ("lun.", 4, 7, 13, 30), ("mar.", 1, 9, 12, 0), ("mer.", 4, 8, 9, 0), ("jeu.", 4, 6, 9, 50)];
    ui.set_wx_days(slint::ModelRc::new(slint::VecModel::from(
        dys.iter().enumerate().map(|(i, (n, k, lo, hi, r))| WxDay {
            name: (*n).into(), sky: *k, rain: if *r >= 20 { format!("{r}%").into() } else { "".into() },
            lo: format!("{lo}°").into(), hi: format!("{hi}°").into(), a: (*lo - 1) as f32 / 12.0, b: (*hi - 1) as f32 / 12.0,
            now: if i == 0 { 0.58 } else { -1.0 },
        }).collect::<Vec<_>>(),
    )));
    ui.set_panel_view(7);
    snap("warm-weather");
    advance(1200);
    snap("open-weather");
    println!("weather h = {:?}", ui.get_hit_rects().row_data(2).map(|r| r.h));
    ui.set_panel_view(0);
    advance(300);
    ui.set_home_tiles(false);
    snap("warm-list");
    advance(300);
    for (v, name) in [(3, "open-view-stash"), (5, "open-view-notifs"), (6, "open-view-cal")] {
        ui.set_panel_view(v);
        snap(&format!("warm-{name}"));
        advance(1200);
        snap(name);
    }
    ui.set_panel_view(0);
    ui.set_home_tiles(true);
    println!("stash h = {:?}", ui.get_hit_rects().row_data(2).map(|r| r.h));
    advance(1500);
    println!("stash h later = {:?}", ui.get_hit_rects().row_data(2).map(|r| r.h));
    ui.set_panel_view(0);
    ui.set_home_tiles(false);
    advance(400);
    // right-click on the panel: pill menu over it
    let p2 = ui.get_hit_rects().row_data(2).unwrap();
    click(at(p2.x + 120.0, 30.0), PointerEventButton::Right);
    advance(200);
    snap("menu-pill");
    // leave everything: menu closes, then the panel
    leave();
    advance(3500);
    for k in 0..20 {
        advance(25);
        if k % 5 == 4 {
            snap(&format!("close-{k}"));
        }
    }
    // window peek: rest on File Explorer (2 windows)
    let fe = names.iter().position(|n| *n == "File Explorer").unwrap() + 1;
    {
        let u = ui.as_weak();
        let ic = solid(20, 20, colors[8]);
        ui.on_wins_request(move |_i| {
            let wins = vec![
                WinItem { title: "orion-v3-win64 : Explorateur de fichiers".into(), icon: ic.clone(), has_icon: true, minimized: false },
                WinItem { title: "Téléchargements".into(), icon: ic.clone(), has_icon: true, minimized: true },
            ];
            u.unwrap().set_wins(slint::ModelRc::new(slint::VecModel::from(wins)));
        });
    }
    let ax = ui.get_hit_rects().row_data(3).unwrap().x;
    move_to(at(ax + 8.0 + fe as f32 * 28.0 + 14.0, 23.0));
    for k in 0..34 {
        advance(20);
        if k == 18 || k == 24 || k == 33 {
            snap(&format!("wins-{k}"));
        }
    }
    let wr = ui.get_hit_rects().row_data(6).unwrap();
    println!("wins rect {:?} cols {}", (wr.x, wr.y, wr.w, wr.h), ui.get_wins_cols());
    // move into the peek and hover the first card
    move_to(at(wr.x + 60.0, wr.y + 60.0));
    advance(400);
    snap("wins-hover-card");
    leave();
    advance(800);

    // quick settings: click the date/time island
    let st = ui.get_hit_rects().row_data(1).unwrap();
    click(at(st.x + st.w / 2.0, 22.0), PointerEventButton::Left);
    for k in 0..24 {
        advance(20);
        if k == 5 || k == 11 || k == 23 {
            snap(&format!("qs-{k}"));
        }
    }
    let st2 = ui.get_hit_rects().row_data(1).unwrap();
    println!("qs rect {:?}", (st2.x, st2.y, st2.w, st2.h));
    move_to(at(st2.x + 40.0, 60.0));
    advance(300);
    snap("qs-open");
    leave();
    advance(1600);

    // Start
    let pin = |n: &str, c: [u8; 4]| StartApp { name: n.into(), icon: solid(32, 32, c), has_icon: true, web: false, kind: "App".into(), detail: r"C:\Program Files\".into(), actions: slint::ModelRc::new(slint::VecModel::from(vec![SharedString::from("Open"), "Run as administrator".into(), "Show in folder".into()])) };
    let pinned = vec![
        pin("Bloodborne", [80, 20, 30, 255]), pin("Buzz", [220, 200, 40, 255]), pin("Capy", [200, 200, 210, 255]),
        pin("Cauldron", [170, 150, 200, 255]), pin("Chatterino7", [60, 140, 220, 255]), pin("Cursor", [40, 40, 40, 255]),
        pin("Discord", [88, 101, 242, 255]), pin("File Explorer", [235, 180, 60, 255]), pin("FL Studio 2026", [235, 120, 60, 255]),
        pin("Google Chrome", [60, 170, 90, 255]), pin("Steam", [30, 50, 80, 255]), pin("Spotify", [30, 215, 96, 255]),
    ];
    ui.set_start_pinned(slint::ModelRc::new(slint::VecModel::from(pinned.clone())));
    ui.set_start_all(slint::ModelRc::new(slint::VecModel::from(pinned.clone())));
    let rec = |n: &str, sub: &str| RecentItem { name: n.into(), sub: sub.into(), icon: solid(24, 24, [200, 200, 210, 255]), has_icon: true };
    ui.set_start_recent(slint::ModelRc::new(slint::VecModel::from(vec![
        rec("Screenshot 2026-12-10 224102.png", "Pictures · now"),
        rec("orion-v3-win64.zip", "Downloads · 2 h"),
        rec("plan.md", "Documents · yesterday"),
        rec("budget.xlsx", "Documents · Monday"),
        rec("Valorant clip.mp4", "Videos · Sunday"),
        rec("notes.txt", "Desktop · last week"),
    ])));
    {
        let u = ui.as_weak();
        let all = pinned.clone();
        ui.on_start_search(move |q| {
            let q = q.to_lowercase();
            let mut r: Vec<StartApp> = all.iter().filter(|a| a.name.to_lowercase().contains(&q)).cloned().collect();
            r.push(StartApp { name: format!("Search the web for \u{201c}{q}\u{201d}").into(), icon: Image::default(), has_icon: false, web: true, kind: "Web search".into(), detail: "Opens Google in your browser.".into(), actions: slint::ModelRc::new(slint::VecModel::from(vec![SharedString::from("Search"), "Copy link".into()])) });
            u.unwrap().set_start_results(slint::ModelRc::new(slint::VecModel::from(r)));
        });
    }
    click(cell(0), PointerEventButton::Left);
    for k in 0..24 {
        advance(20);
        if k == 5 || k == 11 || k == 23 {
            snap(&format!("start-{k}"));
        }
    }
    ui.set_start_query("c".into());
    ui.invoke_start_search("c".into());
    advance(300);
    snap("start-search");
    ui.invoke_close_start();
    advance(800);
    snap("start-closed");

    // memory card: peek on rest, full card on click
    ui.set_mem_top(slint::ModelRc::new(slint::VecModel::from(
        [("Zen", "3.1 GB", 1.0f32, 5usize), ("Discord", "1.4 GB", 0.45, 7), ("Cursor", "1.2 GB", 0.39, 6), ("Valorant", "980 MB", 0.31, 2), ("Explorer", "410 MB", 0.13, 8)]
            .iter()
            .map(|(n, sz, f, c)| MemApp { name: (*n).into(), size: (*sz).into(), frac: *f, icon: solid(18, 18, colors[*c]), has_icon: true })
            .collect::<Vec<_>>(),
    )));
    ui.set_mem_split(MemSplit {
        known: true,
        in_use: 0.62,
        ready: 0.27,
        in_use_text: "19.8 GB".into(),
        ready_text: "8.6 GB".into(),
        free_text: "3.6 GB".into(),
        prog_text: "13.4 GB".into(),
        win_text: "6.4 GB".into(),
        prog_frac: 0.68,
    });
    let m = ui.get_hit_rects().row_data(0).unwrap();
    move_to(at(m.x + 30.0, 20.0));
    advance(300);
    snap("warm-mem");
    advance(600);
    snap("mem-peek");
    click(at(m.x + 30.0, 20.0), PointerEventButton::Left);
    snap("warm-mem2");
    advance(700);
    snap("mem-open");
    leave();
    advance(1200);
    snap("mem-closed");

    // date/time island: quick buttons + volume on hover
    let st = ui.get_hit_rects().row_data(1).unwrap();
    move_to(at(st.x + st.w / 2.0, 20.0));
    advance(300);
    advance(500);
    snap("status-peek");
    // slide over to the memory island: the card morphs across
    let m = ui.get_hit_rects().row_data(0).unwrap();
    move_to(at(m.x + m.w / 2.0, 20.0));
    for k in 0..6 {
        advance(50);
        snap(&format!("morph-{k}"));
    }
    advance(400);
    snap("morph-end");
    leave();
    advance(900);

    // memory island menu
    let m = ui.get_hit_rects().row_data(0).unwrap();
    click(at(m.x + 30.0, 20.0), PointerEventButton::Right);
    advance(200);
    snap("menu-memory");
    ui.invoke_close_menu();
    advance(200);
    // app icon menu (Capy)
    let ax = ui.get_hit_rects().row_data(3).unwrap().x;
    click(at(ax + 8.0 + 4.0 * 28.0 + 14.0, 20.0), PointerEventButton::Right);
    advance(200);
    snap("menu-app");
    ui.invoke_close_menu();
    advance(200);
    // date/time island menu
    let st = ui.get_hit_rects().row_data(1).unwrap();
    click(at(st.x + 40.0, 20.0), PointerEventButton::Right);
    advance(200);
    snap("menu-status");
    ui.invoke_close_menu();
    advance(200);
    // Windows logo menu
    click(at(ax + 8.0 + 14.0, 20.0), PointerEventButton::Right);
    advance(200);
    snap("menu-start");
    ui.invoke_close_menu();
    advance(200);
    // wallpaper pill: peek, then the picker
    let grad = |a: [u8; 3], b: [u8; 3]| {
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(160, 90);
        for (k, p) in buf.make_mut_slice().iter_mut().enumerate() {
            let t = (k % 160) as f32 / 160.0 * 0.6 + (k / 160) as f32 / 90.0 * 0.4;
            let m = |i: usize| (a[i] as f32 * (1.0 - t) + b[i] as f32 * t) as u8;
            *p = Rgba8Pixel { r: m(0), g: m(1), b: m(2), a: 255 };
        }
        Image::from_rgba8(buf)
    };
    ui.set_wp_thumb(grad([120, 190, 240], [90, 160, 90]));
    ui.set_has_wp_thumb(true);
    ui.set_wp_name("Bloom (Windows)".into());
    let pal = [([30, 60, 140], [200, 80, 160]), ([20, 20, 30], [90, 90, 140]), ([240, 180, 90], [200, 60, 60]), ([30, 120, 100], [200, 230, 160]), ([60, 30, 90], [20, 10, 30]), ([120, 190, 240], [90, 160, 90]), ([200, 200, 210], [120, 130, 150])];
    ui.set_wp_list(slint::ModelRc::new(slint::VecModel::from(
        pal.iter().enumerate().map(|(i, (a, b))| WpItem { thumb: grad(*a, *b), has_thumb: true, name: format!("Wallpaper {i}").into(), current: i == 5 }).collect::<Vec<_>>(),
    )));
    advance(600);
    snap("idle-centred");
    let wr = ui.get_hit_rects().row_data(8).unwrap();
    move_to(at(wr.x + 20.0, 20.0));
    advance(300);
    snap("warm-wp");
    advance(700);
    snap("wp-peek");
    click(at(wr.x + 20.0, 20.0), PointerEventButton::Left);
    snap("warm-wp2");
    advance(800);
    snap("wp-picker");
    ui.set_wp_card(0);
    leave();
    advance(800);
    click(at(wr.x + 20.0, 20.0), PointerEventButton::Right);
    advance(250);
    snap("menu-wallpaper");
    ui.invoke_close_menu();
    leave();
    advance(400);
    // no media at all
    ui.set_has_media(false);
    ui.set_timer_active(false);
    advance(600);
    snap("idle-nomedia");
    { let r = ui.get_hit_rects().row_data(2).unwrap(); println!("PILLW {} {}", r.x, r.w); }
    ui.set_focus_active(false); advance(600);
    { let r = ui.get_hit_rects().row_data(2).unwrap(); println!("PILLW-nofocus {} {}", r.x, r.w); }
    snap("idle-nothing");
    ui.set_has_media(true); ui.set_media_title("You Know What".into()); advance(600);
    { let r = ui.get_hit_rects().row_data(2).unwrap(); println!("PILLW-short {} {}", r.x, r.w); }
    snap("idle-short");
    ui.set_focus_active(true); advance(600);

    // Alt+Tab: the open windows hang from the pill
    if only.as_deref().map_or(true, |o| o.starts_with("alt-tab")) {
        let wins = [
            ("Orion v7 — Claude", "Claude", 5usize),
            ("Highguard startup failure diag…", "OpenCode", 1),
            ("Zikzlol - Twitch — Zen Browser", "Zen", 6),
            ("orion-v2-win64 : Explorateur de fichiers", "File Explorer · minimised", 9),
            ("README.md — Zed", "Zed · minimised", 0),
            ("Gestionnaire des tâches", "Task Manager · minimised", 8),
            ("#general-chat | CelTheWitch", "Discord · minimised", 7),
            ("Windows PowerShell", "Terminal · minimised", 4),
        ];
        ui.set_switch_items(slint::ModelRc::new(slint::VecModel::from(
            wins.iter()
                .map(|(t, sub, c)| SwitchItem { title: (*t).into(), sub: (*sub).into(), icon: solid(40, 40, colors[*c]), has_icon: true })
                .collect::<Vec<_>>(),
        )));
        ui.set_switch_sel(1);
        ui.set_switch_open(true);
        advance(120);
        snap("alt-tab-opening");
        for t in [80, 80, 100, 120, 150, 200] {
            advance(t);
            snap("alt-tab-join");
        }
        advance(600);
        snap("alt-tab");
        ui.set_switch_sel(5);
        advance(200);
        snap("alt-tab-sel6");
        ui.set_switch_open(false);
        advance(600);
        snap("alt-tab-closed");
    }

    // v13: the plan usage pill and its peek (sample data)
    {
        let days: Vec<UsageDay> = ["L", "M", "M", "J", "V", "S", "D"].iter().enumerate().map(|(i, l)| UsageDay {
            label: (*l).into(), num: 7 + i as i32, v: [0.45f32, 0.3, 0.62, 0.85, 0.55, 0.0, 0.0][i], future: i > 4, today: i == 4,
        }).collect();
        ui.set_u_days(slint::ModelRc::new(slint::VecModel::from(days)));
        ui.set_usage_visible(true);
        advance(900);
        snap("usage-pill");
        // the peek closes itself 450ms after the pointer leaves, and the
        // preview has no pointer: catch it just before
        ui.set_u_card(1);
        advance(430);
        snap("usage-peek");
        ui.set_u_card(0);
        advance(600);
    }

    // v12: light mode (same wallpaper colour), idle and the open panel
    if only.as_deref().map_or(true, |o| o.starts_with("light")) {
        let keep = [ui.get_island_top(), ui.get_island_bottom(), ui.get_accent(), ui.get_accent_soft(), ui.get_text_c(), ui.get_muted_c(), ui.get_panel_mid(), ui.get_panel_bottom(), ui.get_card_c(), ui.get_tile_on(), ui.get_tile_light(), ui.get_on_tile()];
        let th = orion_core::theme::Theme::build(0xe5, 0x9b, 0xd8, true, false);
        let c = |v: (u8, u8, u8, u8)| slint::Color::from_argb_u8(v.3, v.0, v.1, v.2);
        ui.set_island_top(c(th.island_top));
        ui.set_island_bottom(c(th.island_bottom));
        ui.set_accent(c(th.accent));
        ui.set_accent_soft(c(th.accent_soft));
        ui.set_text_c(c(th.text));
        ui.set_muted_c(c(th.muted));
        ui.set_panel_mid(c(th.panel_mid));
        ui.set_panel_bottom(c(th.panel_bottom));
        ui.set_card_c(c(th.card));
        ui.set_tile_on(c(th.tile_on));
        ui.set_tile_light(c(th.tile_light));
        ui.set_on_tile(c(th.on_tile));
        ui.global::<Ink>().set_light(true);
        advance(1500);
        snap("light-idle");
        click(pill_c, PointerEventButton::Left);
        advance(1500);
        snap("light-open");
        ui.set_pill_open(false);
        advance(900);
        ui.global::<Ink>().set_light(false);
        ui.set_island_top(keep[0]);
        ui.set_island_bottom(keep[1]);
        ui.set_accent(keep[2]);
        ui.set_accent_soft(keep[3]);
        ui.set_text_c(keep[4]);
        ui.set_muted_c(keep[5]);
        ui.set_panel_mid(keep[6]);
        ui.set_panel_bottom(keep[7]);
        ui.set_card_c(keep[8]);
        ui.set_tile_on(keep[9]);
        ui.set_tile_light(keep[10]);
        ui.set_on_tile(keep[11]);
        advance(1500);
    }

    // settings hanging from the pill
    if only.as_deref().map_or(true, |o| o.starts_with("settings")) {
        ui.set_pill_open(false);
        ui.set_menu_open(false);
        ui.set_mem_card(0);
        ui.set_wp_card(0);
        leave();
        ui.set_settings_open(true);
        advance(1500);
        snap("warm-settings");
        advance(800);
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        let mut b = buf.borrow_mut();
        window.draw_if_needed(|r| {
            r.render(&mut b, w as usize);
        });
        let bar_px = b.clone();
        drop(b);
        let theme = [ui.get_island_top(), ui.get_island_bottom(), ui.get_panel_mid(), ui.get_panel_bottom(), ui.get_card_c(), ui.get_accent(), ui.get_text_c(), ui.get_muted_c()];
        let pill = (ui.get_pill_left(), ui.get_pill_width(), ui.get_pill_bottom());
        ui.hide().unwrap();
        render_settings(&window, &t, &out, &bg, &bar_px, w, h, pill, theme);
        render_chat(&window, &t, &out, &bg, &bar_px, w, h, pill, theme);
        render_prompter(&window, &t, &out, &bg);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_chat(
    window: &Rc<MinimalSoftwareWindow>,
    t: &Rc<Cell<Duration>>,
    out: &std::path::Path,
    bg: &image::RgbaImage,
    bar_px: &[PremultipliedRgbaColor],
    bw: u32,
    bh: u32,
    pill: (f32, f32, f32),
    theme: [slint::Color; 8],
) {
    let (w, h) = (560u32, 640u32);
    window.set_size(slint::PhysicalSize::new(w, h));
    let ui = ChatWindow::new().unwrap();
    let g = ui.global::<SetTheme>();
    g.set_top(theme[0]);
    g.set_bottom(theme[1]);
    g.set_mid(theme[2]);
    g.set_panel(theme[3]);
    g.set_card(theme[4]);
    g.set_accent(theme[5]);
    g.set_text(theme[6]);
    g.set_muted(theme[7]);
    let (pl, pw, pb) = pill;
    let sx = (pl + pw / 2.0 - w as f32 / 2.0).clamp(8.0, bw as f32 - w as f32 - 8.0) as i64;
    let sy = (pb + 9.0) as i64;
    ui.set_model_name("claude-opus-5-5".into());
    ui.show().unwrap();
    let buf = RefCell::new(vec![PremultipliedRgbaColor::default(); (w * h) as usize]);
    let turn = |mine: bool, text: &str, error: bool| ChatTurn { mine, text: text.into(), error };
    let scenes: Vec<(&str, bool, Vec<ChatTurn>, bool)> = vec![
        ("chat-nokey", false, vec![], false),
        ("chat-empty", true, vec![], false),
        ("chat-busy", true, vec![turn(true, "What's a good 25-minute focus routine?", false)], true),
        ("chat-talk", true, vec![
            turn(true, "What's a good 25-minute focus routine?", false),
            turn(false, "Try this:\n\n1. Two minutes: write the one thing you will finish.\n2. Twenty minutes: work on only that, phone in another room.\n3. Three minutes: note where you stopped and what comes next.\n\nThen a five-minute break away from the screen.", false),
            turn(true, "And if I get distracted halfway?", false),
            turn(false, "Write the distraction on paper and go back to the task. You deal with the list during the break.", false),
            turn(true, "thanks", false),
            turn(false, "No connection to the service. Check the internet and try again.", true),
        ], false),
        ("chat-history", true, vec![], false),
        ("chat-history-empty", true, vec![], false),
    ];
    for (name, key, turns, busy) in scenes {
        ui.set_has_claude(key);
        ui.set_history_open(name.starts_with("chat-history"));
        let sums: Vec<ChatSummary> = if name == "chat-history" {
            [("What's a good 25-minute focus routine?", "Today, 20:41"), ("Rename 300 photos by date with PowerShell", "Today, 11:02"), ("Trip to Lyon: what to see in two days", "Yesterday, 18:30"), ("Explain the Rust borrow checker simply", "9 Dec 2026")]
                .iter().map(|(t, w)| ChatSummary { title: (*t).into(), when: (*w).into() }).collect()
        } else { vec![] };
        ui.set_chats(slint::ModelRc::new(slint::VecModel::from(sums)));
        ui.set_turns(slint::ModelRc::new(slint::VecModel::from(turns)));
        ui.set_busy(busy);
        for _ in 0..8 {
            t.set(t.get() + Duration::from_millis(60));
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            let mut b = buf.borrow_mut();
            window.draw_if_needed(|r| {
                r.render(&mut b, w as usize);
            });
        }
        let b = buf.borrow();
        let ch = (sy as u32 + h + 12).max(bh);
        let mut img = image::imageops::resize(bg, bw, ch, image::imageops::FilterType::Triangle);
        let over = |img: &mut image::RgbaImage, x: u32, y: u32, s: PremultipliedRgbaColor| {
            let p = *img.get_pixel(x, y);
            let a = s.alpha as u32;
            let mix = |src: u8, dst: u8| (src as u32 + dst as u32 * (255 - a) / 255).min(255) as u8;
            img.put_pixel(x, y, image::Rgba([mix(s.red, p[0]), mix(s.green, p[1]), mix(s.blue, p[2]), 255]));
        };
        for y in 0..bh {
            for x in 0..bw {
                over(&mut img, x, y, bar_px[(y * bw + x) as usize]);
            }
        }
        for y in 0..h {
            for x in 0..w {
                let (xx, yy) = (sx + x as i64, sy + y as i64);
                if xx >= 0 && (xx as u32) < bw && (yy as u32) < ch {
                    over(&mut img, xx as u32, yy as u32, b[(y * w + x) as usize]);
                }
            }
        }
        let img = image::imageops::crop_imm(&img, 0, 0, bw, (sy as u32 + h + 12).min(ch)).to_image();
        img.save(out.join(format!("{name}.png"))).unwrap();
    }
}

#[allow(clippy::too_many_arguments)]
fn render_settings(
    window: &Rc<MinimalSoftwareWindow>,
    t: &Rc<Cell<Duration>>,
    out: &std::path::Path,
    bg: &image::RgbaImage,
    bar_px: &[PremultipliedRgbaColor],
    bw: u32,
    bh: u32,
    pill: (f32, f32, f32),
    theme: [slint::Color; 8],
) {
    let (w, h) = (900u32, 664u32);
    window.set_size(slint::PhysicalSize::new(w, h));
    let ui = SettingsWindow::new().unwrap();
    let g = ui.global::<SetTheme>();
    g.set_top(theme[0]);
    g.set_bottom(theme[1]);
    g.set_mid(theme[2]);
    g.set_panel(theme[3]);
    g.set_card(theme[4]);
    g.set_accent(theme[5]);
    g.set_text(theme[6]);
    g.set_muted(theme[7]);
    let (pl, pw, pb) = pill;
    let sx = (pl + pw / 2.0 - w as f32 / 2.0).clamp(8.0, bw as f32 - w as f32 - 8.0) as i64;
    let sy = (pb - 1.0) as i64;
    ui.set_neck_x(pl - sx as f32);
    ui.set_neck_w(pw);
    ui.set_name("Chamy".into());
    ui.set_greeting("Good afternoon".into());
    ui.set_tray_icons(true);
    ui.set_show_wallpaper(true);
    ui.set_apps_max(2);
    ui.set_version("0.6.0".into());
    ui.set_start_with_windows(true);
    ui.set_hide_taskbar(true);
    ui.set_reserve_top(true);
    ui.set_orion_start(true);
    ui.set_peek_on_hover(true);
    ui.set_show_memory(true);
    ui.set_wallpaper_colors(true);
    ui.set_accent(0);
    ui.set_show_media(true);
    ui.set_show_stash(true);
    ui.set_show_todo(true);
    ui.set_show_notifs(false);
    ui.set_show_cal(true);
    ui.set_town("Paris".into());
    ui.set_timer_presets("5, 10, 25, 45".into());
    ui.set_focus_presets("25, 50, 90".into());
    ui.set_game_mode(true);
    ui.set_game_exes("valorant-win64-shipping.exe, vgc.exe, deadlock.exe, cs2.exe".into());
    let link = |k: &str, n: &str, u: &str| QuickLinkItem { key: k.into(), name: n.into(), url: u.into() };
    ui.set_links(slint::ModelRc::new(slint::VecModel::from(vec![
        link("yt", "YouTube", "https://www.youtube.com/results?search_query={q}"),
        link("wiki", "Wikipedia", "https://en.wikipedia.org/w/index.php?search={q}"),
        link("maps", "Google Maps", "https://www.google.com/maps/search/{q}"),
        link("gh", "GitHub", "https://github.com/search?q={q}"),
    ])));
    ui.show().unwrap();
    let buf = RefCell::new(vec![PremultipliedRgbaColor::default(); (w * h) as usize]);
    ui.set_update_status("Orion 0.7.2 is ready".into());
    ui.set_update_ready(true);
    ui.set_auto_update(true);
    ui.set_startup_animation(true);
    ui.set_stash_alerts(true);
    for page in 0..14 {
        ui.set_page(page);
        for _ in 0..4 {
            t.set(t.get() + Duration::from_millis(300));
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            let mut b = buf.borrow_mut();
            window.draw_if_needed(|r| {
                r.render(&mut b, w as usize);
            });
        }
        let b = buf.borrow();
        let ch = (sy as u32 + h + 12).max(bh);
        let mut img = image::imageops::resize(bg, bw, ch, image::imageops::FilterType::Triangle);
        let over = |img: &mut image::RgbaImage, x: u32, y: u32, s: PremultipliedRgbaColor| {
            let p = *img.get_pixel(x, y);
            let a = s.alpha as u32;
            let mix = |src: u8, dst: u8| (src as u32 + dst as u32 * (255 - a) / 255).min(255) as u8;
            img.put_pixel(x, y, image::Rgba([mix(s.red, p[0]), mix(s.green, p[1]), mix(s.blue, p[2]), 255]));
        };
        for y in 0..bh {
            for x in 0..bw {
                over(&mut img, x, y, bar_px[(y * bw + x) as usize]);
            }
        }
        for y in 0..h {
            for x in 0..w {
                let (xx, yy) = (sx + x as i64, sy + y as i64);
                if xx >= 0 && (xx as u32) < bw && (yy as u32) < ch {
                    over(&mut img, xx as u32, yy as u32, b[(y * w + x) as usize]);
                }
            }
        }
        let img = image::imageops::crop_imm(&img, 0, 0, bw, (sy as u32 + h + 12).min(ch)).to_image();
        img.save(out.join(format!("settings-{page}.png"))).unwrap();
    }
    // v12: "Find a setting", the picked row glowing, the feedback card
    let frame = |name: &str, steps: u32| {
        for _ in 0..steps {
            t.set(t.get() + Duration::from_millis(100));
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            let mut b = buf.borrow_mut();
            window.draw_if_needed(|r| {
                r.render(&mut b, w as usize);
            });
        }
        let b = buf.borrow();
        let mut img = image::RgbaImage::from_pixel(w, h, image::Rgba([18, 18, 22, 255]));
        for y in 0..h {
            for x in 0..w {
                let s = b[(y * w + x) as usize];
                let p = *img.get_pixel(x, y);
                let a = s.alpha as u32;
                let mix = |src: u8, dst: u8| (src as u32 + dst as u32 * (255 - a) / 255).min(255) as u8;
                img.put_pixel(x, y, image::Rgba([mix(s.red, p[0]), mix(s.green, p[1]), mix(s.blue, p[2]), 255]));
            }
        }
        img.save(out.join(format!("{name}.png"))).unwrap();
    };
    ui.set_page(0);
    let hit = |t: &str, p: &str, i: i32| FindHit { title: t.into(), page: p.into(), i };
    ui.set_hits(slint::ModelRc::new(slint::VecModel::from(vec![
        hit("Frosted glass", "Appearance", 2),
        hit("Behind the bar", "Appearance", 2),
        hit("Theme", "Appearance", 2),
    ])));
    ui.invoke_preview_find("glass".into());
    frame("settings-find", 6);
    ui.invoke_preview_pick(0);
    frame("settings-flash", 5);
    frame("settings-flash-end", 20);
    ui.set_fb_open(true);
    ui.set_page(0);
    frame("settings-feedback", 6);
    ui.set_fb_open(false);
}

fn render_prompter(window: &Rc<MinimalSoftwareWindow>, t: &Rc<Cell<Duration>>, out: &std::path::Path, bg: &image::RgbaImage) {
    let (w, h) = (780u32, 300u32);
    window.set_size(slint::PhysicalSize::new(w, h));
    let ui = PrompterWindow::new().unwrap();
    ui.show().unwrap();
    let buf = RefCell::new(vec![PremultipliedRgbaColor::default(); (w * h) as usize]);
    let line = |text: &str, kind: i32| PLine { text: text.into(), kind };
    let scenes: Vec<(&str, bool)> = vec![("prompter-edit", false), ("prompter-read", true)];
    for (name, reading) in scenes {
        ui.set_reading(reading);
        ui.set_script(if reading { "".into() } else { "Hello and welcome to the channel.\nToday we look at a small tool for Windows.".into() });
        ui.set_status("\u{201c}today we look at a small tool\u{201d}".into());
        ui.set_listening(true);
        ui.set_progress("2 / 9".into());
        ui.set_lines(slint::ModelRc::new(slint::VecModel::from(vec![
            line("Hello and welcome to the channel.", -1),
            line("Today we look at a small tool for Windows that replaces the taskbar.", 0),
            line("It sits at the top of every screen.", 1),
            line("Let's see how it works.", 1),
        ])));
        for _ in 0..10 {
            t.set(t.get() + Duration::from_millis(60));
            slint::platform::update_timers_and_animations();
            window.request_redraw();
            let mut b = buf.borrow_mut();
            window.draw_if_needed(|r| {
                r.render(&mut b, w as usize);
            });
        }
        let b = buf.borrow();
        let mut img = image::imageops::resize(bg, 1000, 420, image::imageops::FilterType::Triangle);
        for y in 0..h {
            for x in 0..w {
                let sp = b[(y * w + x) as usize];
                let (xx, yy) = (110 + x, 20 + y);
                let p = *img.get_pixel(xx, yy);
                let a = sp.alpha as u32;
                let mix = |src: u8, dst: u8| (src as u32 + dst as u32 * (255 - a) / 255).min(255) as u8;
                img.put_pixel(xx, yy, image::Rgba([mix(sp.red, p[0]), mix(sp.green, p[1]), mix(sp.blue, p[2]), 255]));
            }
        }
        img.save(out.join(format!("{name}.png"))).unwrap();
    }
}

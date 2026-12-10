//! orion-preview <background.png> <out-dir> [font-family]
//! Renders frames of the bar over a background screenshot.
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Image, LogicalPosition, Model, Rgba8Pixel, SharedPixelBuffer};
use std::cell::Cell;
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bg = image::open(&args[1]).unwrap().to_rgba8();
    let out = std::path::PathBuf::from(&args[2]);
    std::fs::create_dir_all(&out).unwrap();
    let (w, h) = (bg.width(), 300u32.min(bg.height()));

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let t = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(P { window: window.clone(), t: t.clone() })).unwrap();
    window.set_size(slint::PhysicalSize::new(w, h));

    let ui = BarWindow::new().unwrap();
    let colors: [[u8; 4]; 10] = [
        [90, 90, 96, 255], [30, 30, 30, 255], [80, 20, 30, 255], [220, 200, 40, 255], [200, 200, 210, 255],
        [170, 150, 200, 255], [60, 140, 220, 255], [40, 40, 40, 255], [40, 110, 210, 255], [235, 180, 60, 255],
    ];
    let names = ["Bb", "Bloodborne", "Buzz", "Capy", "Cauldron", "Chatterino7", "Cursor", "Discord", "File Explorer", "FL Studio 2026"];
    let apps: Vec<AppItem> = colors
        .iter()
        .zip(names)
        .map(|(c, n)| AppItem { icon: solid(20, 20, *c), has_icon: true, title: n.into(), running: true, active: n == "Cursor" })
        .collect();
    ui.set_apps(slint::ModelRc::new(slint::VecModel::from(apps)));
    ui.set_has_media(true);
    ui.set_media_title("Red Bull Home Ground WATCH PARTY".into());
    ui.set_media_artist("Zikzlol".into());
    ui.set_media_elapsed("134:32".into());
    ui.set_playing(true);
    ui.set_progress(0.4);
    ui.set_has_artwork(true);
    ui.set_artwork(solid(64, 64, [170, 60, 60, 255]));
    if let Some(f) = args.get(3) {
        let _ = f; // font is set in the .slint; Inter is used as fallback on Linux
    }
    ui.show().unwrap();

    let mut buf = vec![PremultipliedRgbaColor::default(); (w * h) as usize];
    let mut frame = 0;
    let mut snap = |name: &str| {
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|r| {
            r.render(&mut buf, w as usize);
        });
        let mut img = image::RgbaImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let s = buf[(y * w + x) as usize];
                let b = bg.get_pixel(x, y);
                let a = s.alpha as u32;
                let mix = |src: u8, dst: u8| (src as u32 + dst as u32 * (255 - a) / 255).min(255) as u8;
                img.put_pixel(x, y, image::Rgba([mix(s.red, b[0]), mix(s.green, b[1]), mix(s.blue, b[2]), 255]));
            }
        }
        // draw the hit-rect outlines in a separate debug image
        img.save(out.join(format!("{frame:02}-{name}.png"))).unwrap();
        frame += 1;
    };
    let advance = |ms: u64| {
        t.set(t.get() + Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
    };

    advance(1000);
    snap("idle");
    let hits = ui.get_hit_rects();
    for r in hits.iter() {
        println!("hit x={:.0} w={:.0} h={:.0}", r.x, r.w, r.h);
    }

    // hover an app (5th app cell)
    let apps_x = hits.row_data(3).unwrap().x;
    let pos = LogicalPosition::new(apps_x + 8.0 + 6.0 * 28.0 + 14.0, 8.0 + 15.0);
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: pos });
    for k in 0..24 {
        advance(16);
        snap(&format!("apphover-{k}"));
    }
    ui.window().dispatch_event(WindowEvent::PointerExited);
    advance(600);

    // click the pill: morph into the panel
    let p = hits.row_data(2).unwrap();
    let pos = LogicalPosition::new(p.x + p.w / 2.0, 20.0);
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: pos });
    advance(500);
    snap("pillhover");
    ui.window().dispatch_event(WindowEvent::PointerPressed { position: pos, button: PointerEventButton::Left });
    ui.window().dispatch_event(WindowEvent::PointerReleased { position: pos, button: PointerEventButton::Left });
    for _ in 0..45 {
        advance(16);
        snap("open");
    }
    // leave: closes after 700 ms
    ui.window().dispatch_event(WindowEvent::PointerExited);
    advance(700);
    for _ in 0..45 {
        advance(16);
        snap("close");
    }
}

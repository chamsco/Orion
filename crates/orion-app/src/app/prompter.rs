//! The teleprompter: a floating card with the script, following the voice.
//! The matching lives in orion-core (`prompter::Tracker`), the listening in
//! orion-platform (`speech`); this file connects them to the window.
use super::*;
use orion_core::prompter::Tracker;
use orion_platform::win::{hotkeys, speech};

thread_local! {
    static ME: RefCell<Weak<RefCell<App>>> = RefCell::new(Weak::new());
}

pub(super) fn init(shared: &Shared) {
    ME.with(|m| *m.borrow_mut() = Rc::downgrade(shared));
}

pub(super) struct PrompterState {
    ui: Option<PrompterWindow>,
    tracker: Option<Tracker>,
    listener: Option<speech::Listener>,
    last_rev: u64,
    size: f32,
    /// the script was changed and not saved yet
    dirty: bool,
    /// Ctrl+Alt+P was pressed: open once the keys are let go (the keys
    /// held down would otherwise go to the new window and Windows would
    /// refuse to give it the focus)
    open_when_free: bool,
}

impl Default for PrompterState {
    fn default() -> Self {
        Self { ui: None, tracker: None, listener: None, last_rev: 0, size: 30.0, dirty: false, open_when_free: false }
    }
}

fn script_path() -> std::path::PathBuf {
    orion_platform::state::data_dir().join("prompter.txt")
}

fn save(app: &mut App) {
    if !app.prompter.dirty {
        return;
    }
    app.prompter.dirty = false;
    if let Some(ui) = app.prompter.ui.as_ref() {
        let _ = std::fs::create_dir_all(orion_platform::state::data_dir());
        let _ = std::fs::write(script_path(), ui.get_script().as_str());
    }
}

pub(super) fn is_open(app: &App) -> bool {
    app.prompter.ui.as_ref().is_some_and(|u| u.window().is_visible())
}

pub(super) fn toggle(app: &mut App) {
    if is_open(app) {
        close(app);
    } else {
        open(app);
    }
}

fn language(app: &App) -> String {
    app.cfg.widgets.prompter_language.clone()
}

pub(super) fn open(app: &mut App) {
    if app.prompter.ui.is_none() {
        let Ok(ui) = PrompterWindow::new() else { return };
        let me = ME.with(|m| m.borrow().clone());
        macro_rules! hook {
            ($on:ident, $f:expr) => {{
                let w = me.clone();
                ui.$on(move || with_app(&w, $f));
            }};
        }
        hook!(on_start, |app| start(app));
        hook!(on_edit, |app| edit(app));
        hook!(on_next, |app| step(app, true));
        hook!(on_prev, |app| step(app, false));
        hook!(on_toggle_listen, |app| toggle_listen(app));
        hook!(on_closed, |app| close(app));
        hook!(on_bigger, |app| resize(app, 2.0));
        hook!(on_smaller, |app| resize(app, -2.0));
        let w = me.clone();
        ui.on_script_edited(move |_| with_app(&w, |app| app.prompter.dirty = true));
        let w = me.clone();
        ui.on_set_position_delta(move |dx, dy| {
            with_app(&w, |app| {
                let Some(ui) = app.prompter.ui.as_ref() else { return };
                let s = ui.window().scale_factor();
                let p = ui.window().position();
                ui.window().set_position(slint::PhysicalPosition::new(p.x + (dx * s) as i32, p.y + (dy * s) as i32));
            })
        });
        let text = std::fs::read_to_string(script_path()).unwrap_or_default();
        ui.set_script(text.into());
        app.prompter.ui = Some(ui);
    }
    let Some(ui) = app.prompter.ui.as_ref() else { return };
    ui.set_reading(false);
    ui.set_size(app.prompter.size);
    place(app);
    let Some(ui) = app.prompter.ui.as_ref() else { return };
    let _ = ui.show();
    ui.window().with_winit_window(|w| w.focus_window());
    if let Some(h) = window_hwnd(ui.window()) {
        overlay::float_on_top(h);
    }
}

/// Top-centre of the first screen, just under the bar (near the camera).
fn place(app: &App) {
    let (Some(ui), Some(b)) = (app.prompter.ui.as_ref(), app.bars.first()) else { return };
    let s = ui.window().scale_factor();
    let (w, y) = (780.0f32, 58.0f32);
    let x = b.mon.x + ((b.mon.w as f32 - w * s) / 2.0) as i32;
    ui.window().set_position(slint::PhysicalPosition::new(x, b.mon.y + (y * s) as i32));
}

pub(super) fn close(app: &mut App) {
    save(app);
    app.prompter.listener = None;
    if let Some(ui) = app.prompter.ui.as_ref() {
        let _ = ui.hide();
    }
}

fn edit(app: &mut App) {
    app.prompter.listener = None;
    app.prompter.tracker = None;
    if let Some(ui) = app.prompter.ui.as_ref() {
        ui.set_reading(false);
        ui.set_status("".into());
    }
}

fn start(app: &mut App) {
    save_now(app);
    let Some(ui) = app.prompter.ui.as_ref() else { return };
    let t = Tracker::new(ui.get_script().as_str());
    if t.sentences().is_empty() {
        return;
    }
    app.prompter.tracker = Some(t);
    ui.set_reading(true);
    ui.invoke_focus_keys();
    show(app);
    listen(app, true);
}

fn save_now(app: &mut App) {
    app.prompter.dirty = true;
    save(app);
}

fn resize(app: &mut App, d: f32) {
    app.prompter.size = (app.prompter.size + d).clamp(20.0, 44.0);
    if let Some(ui) = app.prompter.ui.as_ref() {
        ui.set_size(app.prompter.size);
    }
}

fn step(app: &mut App, forward: bool) {
    if let Some(t) = app.prompter.tracker.as_mut() {
        if forward {
            t.next();
        } else {
            t.prev();
        }
    }
    show(app);
}

fn listen(app: &mut App, on: bool) {
    if on {
        app.prompter.listener = Some(speech::start(&language(app)));
        app.prompter.last_rev = 0;
    } else {
        app.prompter.listener = None;
    }
    show(app);
}

fn toggle_listen(app: &mut App) {
    let on = app.prompter.listener.is_none();
    listen(app, on);
}

/// Fill the window: the sentence before, this one, and the next two.
fn show(app: &App) {
    let (Some(ui), Some(t)) = (app.prompter.ui.as_ref(), app.prompter.tracker.as_ref()) else { return };
    let s = t.sentences();
    let cur = t.current();
    let mut lines: Vec<PLine> = Vec::new();
    if cur > 0 {
        lines.push(PLine { text: s[cur - 1].as_str().into(), kind: -1 });
    }
    if t.is_done() {
        lines.push(PLine { text: "End of the script".into(), kind: 0 });
    } else {
        lines.push(PLine { text: s[cur].as_str().into(), kind: 0 });
        for next in s.iter().skip(cur + 1).take(2) {
            lines.push(PLine { text: next.as_str().into(), kind: 1 });
        }
    }
    ui.set_lines(slint::ModelRc::new(slint::VecModel::from(lines)));
    ui.set_progress(format!("{} / {}", (cur + 1).min(s.len()), s.len()).into());
    ui.set_listening(app.prompter.listener.is_some());
}

/// Every tick: keys from any app, and what the microphone heard.
pub(super) fn tick(app: &mut App) {
    let keys = app.cfg.widgets.prompter_hotkeys && !app.game;
    hotkeys::set_enabled(keys);
    if keys {
        if hotkeys::take(&hotkeys::TOGGLE) {
            tracing::info!("teleprompter key pressed");
            if is_open(app) {
                close(app);
            } else {
                app.prompter.open_when_free = true;
            }
        }
        if app.prompter.open_when_free && !orion_platform::win::user::ctrl_alt_down() {
            app.prompter.open_when_free = false;
            open(app);
        }
        if is_open(app) && app.prompter.tracker.is_some() {
            if hotkeys::take(&hotkeys::NEXT) {
                step(app, true);
            }
            if hotkeys::take(&hotkeys::PREV) {
                step(app, false);
            }
        }
    }
    if !is_open(app) {
        return;
    }
    let Some(l) = app.prompter.listener.as_ref() else { return };
    let heard = l.heard.lock().unwrap().clone();
    let status = match (&heard.error, heard.listening) {
        (Some(e), _) => e.clone(),
        (None, true) if heard.text.is_empty() => "Listening… read the sentence out loud".to_string(),
        (None, true) => format!("“{}”", heard.text),
        (None, false) => "Starting the microphone…".to_string(),
    };
    if let Some(ui) = app.prompter.ui.as_ref() {
        ui.set_status(status.into());
    }
    if heard.rev != app.prompter.last_rev {
        app.prompter.last_rev = heard.rev;
        let moved = app.prompter.tracker.as_mut().is_some_and(|t| t.hear(&heard.text));
        if moved {
            show(app);
        }
    }
}

//! The AI chat window: hangs from the pill like the settings (the two take
//! turns), sends each message on a worker thread and shows the reply.
use super::*;
use orion_platform::win::ai;

thread_local! {
    static ME: RefCell<Weak<RefCell<App>>> = RefCell::new(Weak::new());
}

pub(super) fn init(shared: &Shared) {
    ME.with(|m| *m.borrow_mut() = Rc::downgrade(shared));
}

pub(super) struct ChatState {
    pub ui: Option<ChatWindow>,
    pub turns: Vec<ai::Turn>,
    pub loaded: bool,
    /// every saved chat, newest first; `cur` is the one on screen
    pub chats: Vec<ai::Chat>,
    pub cur: Option<u64>,
    pub query: String,
    /// the chats the history list shows, by id
    pub listed: Vec<u64>,
    /// the reply being waited for
    pub waiting: Option<std::sync::mpsc::Receiver<Result<ai::Turn, String>>>,
}

impl Default for ChatState {
    fn default() -> Self {
        Self { ui: None, turns: Vec::new(), loaded: false, chats: Vec::new(), cur: None, query: String::new(), listed: Vec::new(), waiting: None }
    }
}

fn model_of(app: &App) -> String {
    if app.cfg.ai.provider == "chatgpt" {
        app.cfg.ai.openai_model.clone()
    } else {
        app.cfg.ai.claude_model.clone()
    }
}

fn show_turns(app: &App) {
    let Some(ui) = app.chat.ui.as_ref() else { return };
    let v: Vec<ChatTurn> = app.chat.turns.iter().map(|t| ChatTurn { mine: t.mine, text: t.text.clone().into(), error: t.error }).collect();
    ui.set_turns(slint::ModelRc::new(slint::VecModel::from(v)));
    ui.set_busy(app.chat.waiting.is_some());
}

/// Keep the chat on screen in the saved list.
fn persist(app: &mut App) {
    let c = &mut app.chat;
    if c.turns.is_empty() {
        return;
    }
    let now = chrono::Local::now().timestamp();
    let id = c.cur.unwrap_or_else(|| c.chats.iter().map(|x| x.id).max().unwrap_or(0) + 1);
    c.cur = Some(id);
    c.chats.retain(|x| x.id != id);
    c.chats.insert(0, ai::Chat { id, title: ai::title_of(&c.turns), updated: now, turns: c.turns.clone() });
    ai::save_all(&c.chats);
}

fn when(ts: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(t) = Local.timestamp_opt(ts, 0).single() else { return String::new() };
    let today = Local::now().date_naive();
    let d = t.date_naive();
    if d == today {
        format!("Today, {}", t.format("%H:%M"))
    } else if today.signed_duration_since(d).num_days() == 1 {
        format!("Yesterday, {}", t.format("%H:%M"))
    } else {
        t.format("%-d %b %Y").to_string()
    }
}

/// Fill the history list, filtered by the search box.
fn show_history(app: &mut App) {
    let q = app.chat.query.to_lowercase();
    let hits: Vec<&ai::Chat> = app
        .chat
        .chats
        .iter()
        .filter(|c| q.is_empty() || c.title.to_lowercase().contains(&q) || c.turns.iter().any(|t| t.text.to_lowercase().contains(&q)))
        .collect();
    let listed: Vec<u64> = hits.iter().map(|c| c.id).collect();
    let v: Vec<ChatSummary> = hits.iter().map(|c| ChatSummary { title: c.title.clone().into(), when: when(c.updated).into() }).collect();
    app.chat.listed = listed;
    if let Some(ui) = app.chat.ui.as_ref() {
        ui.set_chats(slint::ModelRc::new(slint::VecModel::from(v)));
    }
}

fn send(app: &mut App, text: String) {
    let text = text.trim().to_string();
    if text.is_empty() || app.chat.waiting.is_some() {
        return;
    }
    app.chat.turns.push(ai::Turn { mine: true, text, raw: None, error: false });
    let (tx, rx) = std::sync::mpsc::channel();
    let (provider, model, history) = (app.cfg.ai.provider.clone(), model_of(app), app.chat.turns.clone());
    let _ = std::thread::Builder::new().name("orion-ai".into()).spawn(move || {
        let _ = tx.send(ai::ask(&provider, &model, &history));
    });
    app.chat.waiting = Some(rx);
    persist(app);
    if let Some(ui) = app.chat.ui.as_ref() {
        ui.set_draft("".into());
    }
    show_turns(app);
}

/// Every tick: pick up a reply, keep the window under the pill.
pub(super) fn tick(app: &mut App) {
    if let Some(rx) = app.chat.waiting.as_ref() {
        match rx.try_recv() {
            Ok(r) => {
                let t = r.unwrap_or_else(|e| ai::Turn { mine: false, text: e, raw: None, error: true });
                app.chat.turns.push(t);
                app.chat.waiting = None;
                persist(app);
                show_turns(app);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                app.chat.waiting = None;
                show_turns(app);
            }
            Err(_) => {}
        }
    }
    if is_open(app) {
        if app.game || app.bars.iter().any(|b| b.ui.get_pill_open() || b.ui.get_start_open()) {
            close(app);
        } else {
            place(app);
        }
    }
}

pub(super) fn open(app: &mut App) {
    // one card hangs from the pill at a time
    if settings::is_open(app) {
        if let Some(s) = app.settings.as_ref() {
            let _ = s.hide();
        }
    }
    if !app.chat.loaded {
        app.chat.chats = ai::load_all();
        if let Some(c) = app.chat.chats.first() {
            app.chat.turns = c.turns.clone();
            app.chat.cur = Some(c.id);
        }
        app.chat.loaded = true;
    }
    if app.chat.ui.is_none() {
        let Ok(ui) = ChatWindow::new() else { return };
        let me = ME.with(|m| m.borrow().clone());
        let w = me.clone();
        ui.on_send(move |t| with_app(&w, |app| send(app, t.to_string())));
        let w = me.clone();
        ui.on_edited(move |t| {
            // Enter (a new line at the end) sends
            if t.ends_with('\n') {
                let t = t.trim_end_matches(['\n', '\r']).to_string();
                with_app(&w, |app| {
                    if app.chat.waiting.is_some() {
                        if let Some(ui) = app.chat.ui.as_ref() {
                            ui.set_draft(t.clone().into());
                        }
                    } else {
                        send(app, t);
                    }
                });
            }
        });
        let w = me.clone();
        ui.on_new_chat(move || {
            with_app(&w, |app| {
                app.chat.turns.clear();
                app.chat.cur = None;
                app.chat.waiting = None;
                show_turns(app);
            })
        });
        let w = me.clone();
        ui.on_search(move |q| {
            with_app(&w, |app| {
                app.chat.query = q.to_string();
                show_history(app);
            })
        });
        let w = me.clone();
        ui.on_pick_chat(move |i| {
            with_app(&w, |app| {
                let Some(id) = app.chat.listed.get(i as usize).copied() else { return };
                if let Some(c) = app.chat.chats.iter().find(|c| c.id == id) {
                    app.chat.turns = c.turns.clone();
                    app.chat.cur = Some(id);
                    // a reply still on its way belongs to the other chat
                    app.chat.waiting = None;
                    show_turns(app);
                }
            })
        });
        let w = me.clone();
        ui.on_delete_chat(move |i| {
            with_app(&w, |app| {
                let Some(id) = app.chat.listed.get(i as usize).copied() else { return };
                app.chat.chats.retain(|c| c.id != id);
                if app.chat.cur == Some(id) {
                    app.chat.turns.clear();
                    app.chat.cur = None;
                    app.chat.waiting = None;
                    show_turns(app);
                }
                ai::save_all(&app.chat.chats);
                show_history(app);
            })
        });
        let w = me.clone();
        ui.on_copy(move |i| {
            with_app(&w, |app| {
                if let Some(t) = app.chat.turns.get(i as usize) {
                    app.stash.send(stash::Command::Copy(t.text.clone()));
                }
            })
        });
        let w = me.clone();
        ui.on_pick(move |p| {
            with_app(&w, |app| {
                let mut c = app.cfg.clone();
                c.ai.provider = p.to_string();
                apply_new_config(app, c);
                save_config(app);
                if let Some(ui) = app.chat.ui.as_ref() {
                    ui.set_model_name(model_of(app).into());
                }
            })
        });
        let w = me.clone();
        ui.on_open_settings(move || {
            with_app(&w, |app| {
                close_now(app);
                settings::open(app, 10);
            })
        });
        let w = me.clone();
        ui.on_closed(move || with_app(&w, |app| close_now(app)));
        app.chat.ui = Some(ui);
    }
    for b in &app.bars {
        b.ui.set_pill_open(false);
        b.ui.set_settings_open(true);
    }
    let Some(ui) = app.chat.ui.as_ref() else { return };
    ui.set_provider(app.cfg.ai.provider.clone().into());
    ui.set_model_name(model_of(app).into());
    ui.set_has_claude(keys::has("anthropic"));
    ui.set_has_chatgpt(keys::has("openai"));
    theme(app);
    show_turns(app);
    place(app);
    let Some(ui) = app.chat.ui.as_ref() else { return };
    ui.set_shown(true);
    let _ = ui.show();
    ui.window().with_winit_window(|w| w.focus_window());
    if let Some(h) = window_hwnd(ui.window()) {
        overlay::float_on_top(h);
    }
}

/// The colours are the settings' global, set on this window's own copy.
pub(super) fn theme(app: &App) {
    let Some(ui) = app.chat.ui.as_ref() else { return };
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
}

pub(super) fn place(app: &App) {
    let (Some(ui), Some(b)) = (app.chat.ui.as_ref(), app.bars.first()) else { return };
    let bw = b.ui.window();
    let s = bw.scale_factor();
    let pos = bw.position();
    let bar_w = bw.size().width as f32 / s;
    let (pl, pw, pb) = (b.ui.get_pill_left(), b.ui.get_pill_width(), b.ui.get_pill_bottom());
    let w = 560.0f32;
    let x = (pl + pw / 2.0 - w / 2.0).clamp(8.0, (bar_w - w - 8.0).max(8.0));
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
    if let Some(h) = window_hwnd(ui.window()) {
        if !overlay::is_topmost(h) {
            overlay::float_on_top(h);
        }
    }
    let p = slint::PhysicalPosition::new(pos.x + (x * s) as i32, pos.y + (y * s) as i32);
    if ui.window().position() != p {
        ui.window().set_position(p);
    }
}

pub(super) fn close(app: &App) {
    if let Some(ui) = app.chat.ui.as_ref() {
        ui.set_shown(false);
    }
}

fn close_now(app: &mut App) {
    if let Some(ui) = app.chat.ui.as_ref() {
        let _ = ui.hide();
    }
    if !settings::is_open(app) {
        for b in &app.bars {
            b.ui.set_settings_open(false);
        }
    }
}

pub(super) fn is_open(app: &App) -> bool {
    app.chat.ui.as_ref().is_some_and(|u| u.window().is_visible())
}

/// Alt+C or the home panel: open, or put it away if it is open.
pub(super) fn toggle(app: &mut App) {
    if is_open(app) {
        close(app);
    } else {
        open(app);
    }
}

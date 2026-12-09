//! Kairos — lean tray-resident reminders/tasks/interval rituals on Rune.
//! See docs/superpowers/specs/2026-12-09-kairos-design.md.

#![forbid(unsafe_code)]

mod alert;
mod model;
mod scheduler;
mod state;
mod store;
mod ui;
mod ui_editor;
mod ui_surfaces;

use alert::{ResolveAction, resolve_active, resolve_toast, resolve_unresolved, tick};
use model::{Kind, local_offset, now_unix};
use rune::{AppHandle, Key, KeyEvent, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx};
use state::{Tab, Kairos};
use std::sync::{Arc, Mutex};
use store::{HistoryEvent, Store};
use ui_editor::Draft;

fn init_state() -> Kairos {
    let path = store::app_data_file();
    let mut s = Kairos::new(Store::load(&path), path);
    // Open with the first active rule selected so the editor pane is alive
    // on first paint instead of an empty placeholder.
    if let Some(r) = s.store.rules.iter().find(|r| r.enabled)
        .or_else(|| s.store.rules.first()).cloned()
    {
        let off = model::local_offset();
        s.draft = Some(Draft::from_rule(&r, off));
    }
    s
}

fn scene_editor(s: &mut Kairos) {
    s.tab = Tab::Rules;
    s.draft = Some(Draft::new(Kind::Task));
}

fn scene_history(s: &mut Kairos) {
    let now = now_unix();
    s.tab = Tab::History;
    s.store.record(HistoryEvent {
        rule_id: 1,
        title: "20-20-20 eye break".into(),
        outcome: model::Outcome::Done,
        at: now - 120,
    });
    s.store.record(HistoryEvent {
        rule_id: 2,
        title: "Drink water".into(),
        outcome: model::Outcome::Ignored,
        at: now - 3600,
    });
}

fn scene_settings(s: &mut Kairos) {
    s.tab = Tab::Settings;
}

fn seed_due(s: &mut Kairos, style: model::AlertStyle, title: &str, kind: model::Kind) {
    let now = now_unix();
    s.store.rules.retain(|r| r.id != 99);
    s.store.rules.push(model::AlertRule {
        id: 99,
        title: title.into(),
        body: "Scene body".into(),
        kind,
        trigger: model::Trigger::At(now - 5),
        style,
        actions: vec![model::ActionKind::Done, model::ActionKind::Snooze, model::ActionKind::Dismiss],
        snooze_mins: 10,
        escalate_after_min: None,
        break_text: "Look at something about 6 metres away.".into(),
        enabled: true,
        done: false,
        created_at: now - 3600,
        next_fire_at: Some(now - 5),
    });
    alert::tick(s, now, model::local_offset());
}

fn scene_blocking(s: &mut Kairos) {
    seed_due(s, model::AlertStyle::ModalBlocking, "Finish the report", model::Kind::Task);
}

fn scene_break(s: &mut Kairos) {
    seed_due(s, model::AlertStyle::FullscreenBreak { break_secs: 20 }, "20-20-20 eye break", model::Kind::Ritual);
}

fn scene_toast(s: &mut Kairos) {
    seed_due(s, model::AlertStyle::ToastPopup { auto_hide_secs: 8 }, "Drink water", model::Kind::Ritual);
}

fn setup_app(s: &mut Kairos, waker: rune::Waker) {
    let sched = s.sched.clone();
    sched.arm(alert::deadlines(s));
    sched.spawn(move || waker());
}

fn on_key_main(_s: &mut Kairos, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Command('q') => {
            tx.quit();
            true
        }
        Key::Command('w') => {
            tx.close_window();
            true
        }
        _ => false,
    }
}

fn on_close_main(_s: &mut Kairos, _tx: &mut Tx) {
    eprintln!("kairos: window closed; still running in the tray");
}

fn tray_icon() -> TrayIcon {
    const SIZE: u32 = 44;
    let center = (SIZE as f32 - 1.0) * 0.5;
    let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let ring = (1.5 - (dist - 12.5).abs()).clamp(0.0, 1.0);
            let dot = (4.5 - dist).clamp(0.0, 1.0);
            // Kairos mark: a ring with a gap at the top (the arrow's opening).
            let ang = dy.atan2(dx);
            let in_gap = (ang + std::f32::consts::FRAC_PI_2).abs() < 0.38;
            let alpha = if in_gap && dist > 8.0 { 0 } else { (ring.max(dot) * 255.0).round() as u8 };
            let idx = ((y * SIZE + x) * 4) as usize;
            pixels[idx..idx + 4].copy_from_slice(&[89, 166, 255, alpha]);
        }
    }
    TrayIcon::rgba(SIZE, SIZE, pixels).template(true)
}

fn tray_menu(paused: bool, next_label: &str) -> Vec<TrayItem> {
    vec![
        TrayItem::action("open", "Open Kairos"),
        TrayItem::action("next", next_label.to_string()),
        TrayItem::check("pause", "Pause all", paused),
        TrayItem::Separator,
        TrayItem::action("quit", "Quit"),
    ]
}

fn create_tray(handle: &AppHandle<Kairos>) {
    let slot: Arc<Mutex<Option<Tray>>> = Arc::new(Mutex::new(None));
    let slot_for_state = slot.clone();
    handle.update(move |s: &mut Kairos, _tx: &mut Tx| {
        s.tray_slot = Some(slot_for_state);
    });
    let app_cb = handle.clone();
    let spec = TraySpec::new("dev.kairos", "Kairos", tray_icon())
        .tooltip("Kairos")
        .menu(tray_menu(false, "Next: —"));
    match Tray::new(spec, move |event| match event {
        TrayEvent::Activate { token } => {
            if let Some(t) = token {
                app_cb.activate(t);
            } else {
                app_cb.open();
            }
        }
        TrayEvent::Menu(id) => match id.as_str() {
            "open" | "next" => app_cb.open(),
            "pause" => {
                let app = app_cb.clone();
                app.update(|s: &mut Kairos, _tx: &mut Tx| {
                    s.paused = !s.paused;
                    s.fx.tray_dirty = true;
                });
            }
            "quit" => app_cb.quit(),
            _ => {}
        },
        _ => {}
    }) {
        Ok(tray) => {
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tray);
        }
        Err(err) => eprintln!("kairos: tray unavailable: {err}"),
    }
}

fn init_notify(handle: AppHandle<Kairos>) {
    let identity = rune_notify::Identity::new("dev.kairos", "Kairos");
    if let Err(e) = rune_notify::register(&identity) {
        eprintln!("kairos: notification registration failed: {e}");
    }
    rune_notify::request_permission(|p| eprintln!("kairos: notification permission: {p:?}"));
    rune_notify::on_click(move |click| {
        let Some(occ) = click.id.strip_prefix("occ-").and_then(|n| n.parse::<u64>().ok()) else {
            return;
        };
        let action = match click.action() {
            Some("done") => ResolveAction::Outcome(model::Outcome::Done),
            Some("snooze") => ResolveAction::Snooze,
            _ => return,
        };
        handle.update(move |s: &mut Kairos, _tx: &mut Tx| {
            let now = now_unix();
            let off = local_offset();
            if !resolve_unresolved(s, occ, action, now, off)
                && !resolve_toast(s, occ, action, now, off)
            {
                resolve_active(s, occ, action, now, off);
            }
            tick(s, now, off);
        });
    });
}

/// Apply the launch-at-login setting off the UI thread (Rune's login-item
/// calls may block briefly); the result is written back into settings.
pub fn apply_launch_at_login(app: Option<AppHandle<Kairos>>, enabled: bool) {
    std::thread::spawn(move || {
        let opts = rune::login_item::LoginItemOptions::default()
            .app_id("dev.kairos")
            .display_name("Kairos")
            .args(["--background"]);
        let result = if enabled {
            rune::login_item::enable_with(&opts)
        } else {
            rune::login_item::disable_with(&opts)
        };
        let applied = match result {
            Ok(st) => st.is_enabled(),
            Err(e) => {
                eprintln!("kairos: launch-at-login change failed: {e}");
                rune::login_item::status_with(&opts).is_enabled()
            }
        };
        if let Some(app) = app {
            app.update(move |s: &mut Kairos, _tx: &mut Tx| {
                if s.store.settings.launch_at_login != applied {
                    s.store.settings.launch_at_login = applied;
                    s.mark_dirty();
                }
            });
        }
    });
}

fn is_headless(args: &[String]) -> bool {
    args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--snap"
                | "--tree"
                | "--script"
                | "--list-scenes"
                | "--list-windows"
                | "--list-stories"
                | "--window"
                | "--frames"
                | "--strip"
                | "--trace"
                | "--video"
                | "--html"
                | "--desktop"
                | "--first-pixels"
                | "--json"
                | "--seekable"
        )
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let headless = is_headless(&args);
    let background_start = args.iter().any(|a| a == "--background");

    let spec = rune::AppSpec {
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        poll: Some(ui_surfaces::poll_app),
        setup: Some(setup_app),
        on_key: Some(on_key_main),
        scenes: &[
            ("main", |_| {}),
            ("editor", scene_editor),
            ("history", scene_history),
            ("settings", scene_settings),
            ("blocking", scene_blocking),
            ("break", scene_break),
            ("toast", scene_toast),
        ],
        min_size: Some((400.0, 480.0)),
        ..rune::AppSpec::new("Kairos", (920.0, 620.0), init_state, ui::view)
    };
    let mut app = rune::App::new(spec)
        .keep_running()
        .on_close(on_close_main);
    if background_start && !headless {
        app = app.windowless();
    }
    if !headless {
        app = app.single_instance_dbus(true);
    }

    let handle = app.handle();
    {
        let h = handle.clone();
        handle.update(move |s: &mut Kairos, _tx: &mut Tx| {
            s.app_handle = Some(h);
            s.notify_enabled = !headless;
        });
    }
    if !headless {
        init_notify(handle.clone());
        create_tray(&handle);
    }

    app.run();
}

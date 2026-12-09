//! TaskHub — lean tray-resident reminders/tasks/interval rituals on Rune.
//! See docs/superpowers/specs/2026-12-09-taskhub-design.md.

#![forbid(unsafe_code)]

mod alert;
mod model;
mod scheduler;
mod state;
mod store;
mod ui;
mod ui_editor;
mod ui_surfaces;

use model::{Kind, now_unix};
use state::{Tab, TaskHub};
use store::{HistoryEvent, Store};
use ui_editor::Draft;

fn init_state() -> TaskHub {
    let path = store::app_data_file();
    TaskHub::new(Store::load(&path), path)
}

fn scene_editor(s: &mut TaskHub) {
    s.tab = Tab::Rules;
    s.draft = Some(Draft::new(Kind::Task));
}

fn scene_history(s: &mut TaskHub) {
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

fn scene_settings(s: &mut TaskHub) {
    s.tab = Tab::Settings;
}

fn seed_due(s: &mut TaskHub, style: model::AlertStyle, title: &str, kind: model::Kind) {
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

fn scene_blocking(s: &mut TaskHub) {
    seed_due(s, model::AlertStyle::ModalBlocking, "Finish the report", model::Kind::Task);
}

fn scene_break(s: &mut TaskHub) {
    seed_due(s, model::AlertStyle::FullscreenBreak { break_secs: 20 }, "20-20-20 eye break", model::Kind::Ritual);
}

fn scene_toast(s: &mut TaskHub) {
    seed_due(s, model::AlertStyle::ToastPopup { auto_hide_secs: 8 }, "Drink water", model::Kind::Ritual);
}

fn main() {
    rune::run(rune::AppSpec {
        poll: Some(ui_surfaces::poll_app),
        scenes: &[
            ("main", |_| {}),
            ("editor", scene_editor),
            ("history", scene_history),
            ("settings", scene_settings),
            ("blocking", scene_blocking),
            ("break", scene_break),
            ("toast", scene_toast),
        ],
        ..rune::AppSpec::new("TaskHub", (760.0, 540.0), init_state, ui::view)
    });
}

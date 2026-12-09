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

fn main() {
    rune::run(rune::AppSpec {
        scenes: &[
            ("main", |_| {}),
            ("editor", scene_editor),
            ("history", scene_history),
            ("settings", scene_settings),
        ],
        ..rune::AppSpec::new("TaskHub", (760.0, 540.0), init_state, ui::view)
    });
}

//! TaskHub — skeleton replaced task-by-task per docs/superpowers/plans/2026-12-09-taskhub.md.

#![forbid(unsafe_code)]

mod alert;
mod model;
mod scheduler;
mod state;
mod store;

use rune::tok::{self, type_};
use rune::{AppSpec, Cx, El, col, text};

struct State;

fn view(_s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    col().w_full().h_full().center().gap(12.0).fill(t.bg)
        .child(text("TaskHub").font(type_::TITLE).color(t.text))
        .child(text("Scaffold — building…").font(type_::BODY).color(t.text_secondary))
}

fn main() {
    rune::run(AppSpec::new("TaskHub", (760.0, 540.0), || State, view));
}

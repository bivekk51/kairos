//! Alert surfaces: shared alert window (closable / blocking / full-screen
//! break), toast overlay, OS notification posting, and the `poll`/`apply_fx`
//! glue that turns engine `TickFx` into real windows.

use crate::alert::{ResolveAction, deadlines, resolve_active, resolve_toast, tick};
use crate::model::*;
use crate::state::{TaskHub, ToastState};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};
use rune::{
    Align, CloseResponse, Cx, El, Key, KeyEvent, OverlaySpec, SharedWindowSpec, TextStyle, Tx,
    col, row, text,
};

/// Escape handling for the alert window: swallowed for Blocking/Break,
/// dismisses a closable modal. Returns true if the key was consumed.
pub fn alert_escape(s: &mut TaskHub) -> bool {
    let Some(fg) = s.foreground.clone() else { return false };
    match fg.style {
        AlertStyle::ModalBlocking | AlertStyle::FullscreenBreak { .. } => true,
        _ => resolve_active(s, fg.occ, ResolveAction::Outcome(Outcome::Dismissed), now_unix(), local_offset()),
    }
}

/// Window-close handling: Defer (keep open) for Blocking/Break; a closable
/// modal resolves Dismissed and closes.
pub fn alert_close_request(s: &mut TaskHub) -> CloseResponse {
    let Some(fg) = s.foreground.clone() else { return CloseResponse::Close };
    match fg.style {
        AlertStyle::ModalBlocking | AlertStyle::FullscreenBreak { .. } => CloseResponse::Defer,
        _ => {
            // Resolve now, but Defer: the fx path (next poll) closes via the
            // stored handle. Returning Close here would destroy the window
            // while state believes it open — wedging any queued alert.
            resolve_active(s, fg.occ, ResolveAction::Outcome(Outcome::Dismissed), now_unix(), local_offset());
            CloseResponse::Defer
        }
    }
}

fn on_key_capture(s: &mut TaskHub, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    ev.key == Key::Escape && alert_escape(s)
}

fn on_close_request(s: &mut TaskHub, _tx: &mut Tx) -> CloseResponse {
    alert_close_request(s)
}

pub fn alert_spec() -> SharedWindowSpec<TaskHub> {
    SharedWindowSpec::new("alert", "TaskHub Alert", (520.0, 360.0), alert_view)
        .poll(poll_app)
        .on_key_capture(on_key_capture)
        .on_close_request(on_close_request)
}

fn resolve_f<F: Fn(&mut TaskHub, u64, ResolveAction, i64, time::UtcOffset) -> bool>(
    occ: u64,
    action: ResolveAction,
    f: F,
) -> impl Fn(&mut TaskHub) {
    move |s: &mut TaskHub| {
        f(s, occ, action, now_unix(), local_offset());
    }
}

pub fn alert_view(s: &TaskHub, cx: &mut Cx<TaskHub>) -> El {
    let k = rune_theme_opencode::kit(cx.system_dark());
    let Some(fg) = &s.foreground else {
        return col().w_full().h_full().fill(k.c.bg_base);
    };
    match fg.style {
        AlertStyle::FullscreenBreak { .. } => break_view(fg, k),
        _ => modal_view(fg, k, fg.style == AlertStyle::ModalClosable),
    }
}

fn break_view(fg: &crate::alert::ActiveAlert, k: &Kit) -> El {
    let occ = fg.occ;
    let remaining = fg.break_end.map(|e| (e - now_unix()).max(0)).unwrap_or(0);
    let mut buttons = row().key("break-buttons").gap(8.0).center();
    if fg.actions.contains(&ActionKind::Done) {
        buttons = buttons.child(Button::new("Done")
            .variant(ButtonVariant::Contrast)
            .control_size(ControlSize::Large)
            .on_press(resolve_f(occ, ResolveAction::Outcome(Outcome::Done), resolve_active))
            .build(k)
            .key("alert-done"));
    }
    if fg.actions.contains(&ActionKind::Snooze) {
        buttons = buttons.child(Button::new(format!("Snooze {}m", fg.snooze_mins))
            .on_press(resolve_f(occ, ResolveAction::Snooze, resolve_active))
            .build(k)
            .key("alert-snooze"));
    }
    col().w_full().h_full().center().gap(16.0)
        .fill(k.c.bg_deep)
        .child(text(fg.title.clone()).font(TextStyle::new(20.0, 600.0)).color(k.c.text_base))
        .child(text(if fg.break_text.is_empty() { "Take a break.".to_string() } else { fg.break_text.clone() })
            .font(k.ty.ui).color(k.c.text_muted))
        .child(text(format!("{remaining}s")).key("break-countdown")
            .font(TextStyle::new(64.0, 300.0)).color(k.c.text_base))
        .child(buttons)
}

fn modal_view(fg: &crate::alert::ActiveAlert, k: &Kit, closable: bool) -> El {
    let occ = fg.occ;
    let mut card = col().key("alert-card").w(420.0).gap(12.0).padding(24.0)
        .radius(k.radius.xl)
        .fill(k.c.layer_02)
        .border(1.0, k.c.border_weak)
        .shadow(2.0, 12.0, k.c.scrim);
    let mut header = row().w_full().justify_between().center_y()
        .child(text(fg.title.clone()).font(TextStyle::new(16.0, 600.0)).color(k.c.text_base).grow(1.0));
    if closable {
        header = header.child(Button::new("×")
            .variant(ButtonVariant::Ghost)
            .on_press(resolve_f(occ, ResolveAction::Outcome(Outcome::Dismissed), resolve_active))
            .build(k)
            .key("alert-close"));
    }
    card = card.child(header);
    if !fg.body.is_empty() {
        card = card.child(text(fg.body.clone()).font(k.ty.ui).color(k.c.text_muted));
    }
    let mut buttons = row().key("alert-buttons").gap(8.0);
    if fg.actions.contains(&ActionKind::Done) {
        buttons = buttons.child(Button::new("Done")
            .variant(ButtonVariant::Contrast)
            .control_size(ControlSize::Large)
            .on_press(resolve_f(occ, ResolveAction::Outcome(Outcome::Done), resolve_active))
            .build(k)
            .key("alert-done"));
    }
    if fg.actions.contains(&ActionKind::Snooze) {
        buttons = buttons.child(Button::new(format!("Snooze {}m", fg.snooze_mins))
            .on_press(resolve_f(occ, ResolveAction::Snooze, resolve_active))
            .build(k)
            .key("alert-snooze"));
    }
    if closable && fg.actions.contains(&ActionKind::Dismiss) {
        buttons = buttons.child(Button::new("Dismiss")
            .variant(ButtonVariant::Ghost)
            .on_press(resolve_f(occ, ResolveAction::Outcome(Outcome::Dismissed), resolve_active))
            .build(k)
            .key("alert-dismiss"));
    }
    card = card.child(buttons);

    let backdrop = col().w_full().h_full().center()
        .fill(k.c.scrim)
        .child(card);
    if closable {
        backdrop.on_press(resolve_f(occ, ResolveAction::Outcome(Outcome::Dismissed), resolve_active))
    } else {
        backdrop.on_press(|_s: &mut TaskHub| {})
    }
}

pub fn toast_view(s: &ToastState, cx: &mut Cx<ToastState>) -> El {
    let k = rune_theme_opencode::kit(cx.system_dark());
    let occ = s.occ;
    let act = |action: ResolveAction| move |st: &mut ToastState| {
        let occ = occ;
        if let Some(app) = st.app.clone() {
            app.update(move |mh: &mut TaskHub, _tx: &mut Tx| {
                let now = now_unix();
                let off = local_offset();
                resolve_toast(mh, occ, action, now, off);
                tick(mh, now, off);
            });
        }
    };
    let mut card = col().key("toast-card").w_full().gap(8.0).padding(14.0)
        .radius(k.radius.lg)
        .fill(k.c.layer_02)
        .border(1.0, k.c.border_weak)
        .shadow(8.0, 24.0, k.c.scrim)
        .child(text(s.title.clone()).font(k.ty.ui_medium).color(k.c.text_base));
    if !s.body.is_empty() {
        card = card.child(text(s.body.clone()).font(k.ty.small).color(k.c.text_muted));
    }
    let mut buttons = row().key("toast-buttons").gap(8.0);
    if s.actions.contains(&ActionKind::Done) {
        buttons = buttons.child(Button::new("Done")
            .variant(ButtonVariant::Contrast)
            .on_press(act(ResolveAction::Outcome(Outcome::Done)))
            .build(k)
            .key("toast-done"));
    }
    if s.actions.contains(&ActionKind::Snooze) {
        buttons = buttons.child(Button::new(format!("Snooze {}m", s.snooze_mins))
            .on_press(act(ResolveAction::Snooze))
            .build(k)
            .key("toast-snooze"));
    }
    if s.actions.contains(&ActionKind::Dismiss) {
        buttons = buttons.child(Button::new("Dismiss")
            .variant(ButtonVariant::Ghost)
            .on_press(act(ResolveAction::Outcome(Outcome::Dismissed)))
            .build(k)
            .key("toast-dismiss"));
    }
    card.child(buttons)
}

fn show_toast(s: &mut TaskHub, ts: ToastState) {
    if let Some(old) = s.toast_handle.take() {
        old.close();
    }
    if let Some(app) = &s.app_handle {
        let handle = app.overlay(move || {
            (
                OverlaySpec::new("taskhub-toast", (340.0, 120.0), toast_view)
                    .margin(16.0)
                    .align(Align::End)
                    .inset(12.0)
                    .interactive(true),
                ts,
            )
        });
        handle.show();
        s.toast_handle = Some(handle);
    }
}

pub(crate) fn post_notification(occ: u64, title: &str, body: &str) {
    let n = rune_notify::Notification::new(format!("occ-{occ}"), title.to_string())
        .body(body.to_string())
        .action("done", "Done")
        .action("snooze", "Snooze");
    let _ = rune_notify::post(&n);
}

/// Drain engine side-effect requests into real windows/notifications.
pub fn apply_fx(s: &mut TaskHub, tx: &mut Tx) {
    let fx = std::mem::take(&mut s.fx);
    if fx.hide_toast {
        if let Some(h) = s.toast_handle.take() {
            h.close();
        }
    }
    if fx.open_alert && s.alert_handle.is_none() {
        s.alert_handle = Some(tx.open_shared_window(alert_spec()));
    }
    if fx.close_alert {
        if let Some(h) = s.alert_handle.take() {
            h.close();
        }
    }
    if let Some(ts) = fx.show_toast {
        show_toast(s, ts);
    }
    if s.notify_enabled {
        for (occ, title, body) in &fx.post_notify {
            post_notification(*occ, title, body);
        }
    }
}

/// Save when dirty; on failure keep the dirty flag (next poll retries) and log.
pub fn persist(s: &mut TaskHub) -> bool {
    if !s.dirty {
        return true;
    }
    match s.store.save(&s.store_path) {
        Ok(()) => {
            s.dirty = false;
            true
        }
        Err(e) => {
            eprintln!("taskhub: saving {} failed: {e}", s.store_path.display());
            false
        }
    }
}

/// Shared `AppSpec::poll`/`SharedWindowSpec::poll`: tick the engine, apply
/// effects, re-arm the scheduler thread, persist when dirty.
fn tray_menu(paused: bool, next_label: &str) -> Vec<rune::TrayItem> {
    vec![
        rune::TrayItem::action("open", "Open TaskHub"),
        rune::TrayItem::action("next", next_label.to_string()),
        rune::TrayItem::check("pause", "Pause all", paused),
        rune::TrayItem::Separator,
        rune::TrayItem::action("quit", "Quit"),
    ]
}

fn tray_refresh(s: &mut TaskHub) {
    s.fx.tray_dirty = false;
    if let Some(slot) = &s.tray_slot {
        if let Ok(g) = slot.lock() {
            if let Some(tray) = g.as_ref() {
                let next = crate::ui::next_up_label(s, now_unix(), local_offset());
                tray.set_menu(tray_menu(s.paused, &next));
                tray.set_tooltip(format!("TaskHub — {next}"));
            }
        }
    }
}

pub fn poll_app(s: &mut TaskHub, _t: f64, tx: &mut Tx) -> bool {
    let now = now_unix();
    let off = local_offset();
    let tray_dirty = s.fx.tray_dirty;
    let changed = tick(s, now, off);
    apply_fx(s, tx);
    if tray_dirty || s.fx.tray_dirty {
        tray_refresh(s);
    }
    s.sched.arm(deadlines(s));
    persist(s);
    let break_visible = matches!(s.foreground.as_ref().map(|f| f.style), Some(AlertStyle::FullscreenBreak { .. }));
    changed || break_visible
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alert::tick;
    use crate::state::TaskHub;
    use crate::store::Store;
    use rune::{Env, Runtime};
    use std::path::PathBuf;
    use time::UtcOffset;

    const T: i64 = 1_700_000_000;

    fn hub_with(style: AlertStyle) -> TaskHub {
        let mut store = Store::default_with_presets(T);
        store.rules = vec![AlertRule {
            id: 1,
            title: "Test alert".into(),
            body: "Body text".into(),
            kind: Kind::Reminder,
            trigger: Trigger::At(T),
            style,
            actions: vec![ActionKind::Done, ActionKind::Snooze, ActionKind::Dismiss],
            snooze_mins: 10,
            escalate_after_min: None,
            break_text: "Look away".into(),
            enabled: true,
            done: false,
            created_at: T - 100,
            next_fire_at: Some(T),
        }];
        let mut s = TaskHub::new(store, PathBuf::from("unused.json"));
        tick(&mut s, T, UtcOffset::UTC);
        assert!(s.foreground.is_some(), "alert should be foreground");
        s
    }

    fn tap(rt: &mut Runtime<TaskHub>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("key {key} not found"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn escape_is_swallowed_for_blocking_and_break() {
        for style in [AlertStyle::ModalBlocking, AlertStyle::FullscreenBreak { break_secs: 20 }] {
            let mut s = hub_with(style);
            assert!(alert_escape(&mut s), "escape consumed for {style:?}");
            assert!(s.foreground.is_some(), "still showing for {style:?}");
        }
    }

    #[test]
    fn escape_dismisses_closable() {
        let mut s = hub_with(AlertStyle::ModalClosable);
        assert!(alert_escape(&mut s));
        assert!(s.foreground.is_none());
        assert!(!s.store.rules[0].enabled);
    }

    #[test]
    fn close_request_defers_all_styles_and_resolves_closable() {
        let mut s = hub_with(AlertStyle::ModalBlocking);
        assert!(matches!(alert_close_request(&mut s), CloseResponse::Defer));
        assert!(s.foreground.is_some());
        // Closable: resolve now, but Defer — apply_fx closes via the handle on
        // the next poll, so a queued alert's window is never wedged.
        let mut s = hub_with(AlertStyle::ModalClosable);
        assert!(matches!(alert_close_request(&mut s), CloseResponse::Defer));
        assert!(s.foreground.is_none());
        assert!(s.fx.close_alert, "close goes through the fx path");
    }

    #[test]
    fn blocking_view_has_no_close_button_and_done_resolves() {
        let s = hub_with(AlertStyle::ModalBlocking);
        let env = Env { system_dark: true, scale: 2.0 };
        let mut rt = Runtime::new(s, alert_view, (520.0, 360.0), env);
        rt.frame(0.0);
        assert!(rt.find("alert-close").is_none(), "blocking must have no close affordance");
        assert!(rt.find("alert-done").is_some());
        tap(&mut rt, "alert-done");
        assert!(rt.state.foreground.is_none());
    }

    #[test]
    fn break_view_shows_countdown_and_done_resolves() {
        let s = hub_with(AlertStyle::FullscreenBreak { break_secs: 20 });
        let env = Env { system_dark: true, scale: 2.0 };
        let mut rt = Runtime::new(s, alert_view, (520.0, 360.0), env);
        rt.frame(0.0);
        assert!(rt.find("break-countdown").is_some());
        tap(&mut rt, "alert-done");
        assert!(rt.state.foreground.is_none());
    }

    #[test]
    fn persist_keeps_dirty_on_failure() {
        // store_path pointing at an existing directory: save must fail.
        let dir = std::env::temp_dir().join(format!("taskhub-persist-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = TaskHub::new(Store::default_with_presets(1_700_000_000), dir.clone());
        s.dirty = true;
        assert!(!persist(&mut s), "save to a directory path fails");
        assert!(s.dirty, "dirty stays set for retry");
        let file = dir.join("store.json");
        let mut s2 = TaskHub::new(Store::default_with_presets(1_700_000_000), file);
        s2.dirty = true;
        assert!(persist(&mut s2));
        assert!(!s2.dirty);
    }

    #[test]
    fn toast_view_renders_actions() {
        let ts = ToastState {
            app: None,
            occ: 7,
            title: "Water".into(),
            body: "Drink".into(),
            actions: vec![ActionKind::Done, ActionKind::Dismiss],
            snooze_mins: 10,
        };
        let env = Env { system_dark: true, scale: 2.0 };
        let mut rt = Runtime::new(ts, toast_view, (340.0, 120.0), env);
        rt.frame(0.0);
        assert!(rt.find("toast-done").is_some());
        assert!(rt.find("toast-dismiss").is_some());
        assert!(rt.find("toast-snooze").is_none());
    }
}

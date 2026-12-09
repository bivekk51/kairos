//! Alert engine: firing, queueing, escalation, snooze, outcomes.
//! `tick` is pure state transition (no Tx, no windows, no I/O beyond marking
//! dirty); the poll wrapper drains `TickFx` into real Rune/notify calls.

use crate::model::*;
use crate::state::{TaskHub, ToastState};
use crate::store::{CatchUp, HistoryEvent};
use time::UtcOffset;

#[derive(Default)]
pub struct TickFx {
    pub open_alert: bool,
    pub close_alert: bool,
    pub show_toast: Option<ToastState>,
    pub hide_toast: bool,
    /// (occurrence, title, body)
    pub post_notify: Vec<(u64, String, String)>,
    pub tray_dirty: bool,
}

#[derive(Clone, Debug)]
pub struct PendingFire {
    pub occ: u64,
    pub rule_id: u64,
    pub scheduled_fire: i64,
    pub escalated: bool,
    pub hardcap_used: bool,
    /// Queue class: 0 escalated blocking, 1 blocking/break, 2 closable.
    pub rank: u8,
}

#[derive(Clone, Debug)]
pub struct ActiveAlert {
    pub occ: u64,
    pub rule_id: u64,
    pub style: AlertStyle,
    pub scheduled_fire: i64,
    pub shown_at: i64,
    pub escalate_at: Option<i64>,
    pub hardcap_at: Option<i64>,
    pub break_end: Option<i64>,
    pub escalated: bool,
    pub hardcap_used: bool,
    pub title: String,
    pub body: String,
    pub break_text: String,
    pub actions: Vec<ActionKind>,
    pub snooze_mins: u32,
}

#[derive(Clone, Debug)]
pub struct ActiveToast {
    pub occ: u64,
    pub rule_id: u64,
    pub scheduled_fire: i64,
    pub expires_at: i64,
    pub escalate_at: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct Unresolved {
    pub occ: u64,
    pub rule_id: u64,
    pub scheduled_fire: i64,
    pub resolve_at: i64,
    pub escalate_at: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct SnoozeTimer {
    pub at: i64,
    pub occ: u64,
    pub rule_id: u64,
    pub escalated: bool,
    pub hardcap_used: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolveAction {
    Outcome(Outcome),
    Snooze,
}

#[derive(Clone, Copy, Default)]
struct FireFlags {
    escalated: bool,
    hardcap_used: bool,
}

fn record(s: &mut TaskHub, rule_id: u64, outcome: Outcome, now: i64) {
    let title = s.rule(rule_id).map(|r| r.title.clone()).unwrap_or_default();
    s.store.record(HistoryEvent { rule_id, title, outcome, at: now });
    s.mark_dirty();
}

/// Resolve an occurrence on its rule: history + lifecycle matrix.
fn finish(s: &mut TaskHub, rule_id: u64, outcome: Outcome, scheduled_fire: i64, action_at: i64, off: UtcOffset) {
    record(s, rule_id, outcome, action_at);
    if let Some(rule) = s.rule_mut(rule_id) {
        resolve_outcome(rule, outcome, scheduled_fire, action_at, off);
    }
    s.mark_dirty();
}

fn sync_alert_window(s: &mut TaskHub) {
    let want = s.foreground.is_some();
    if want && !s.alert_window_open {
        s.fx.open_alert = true;
        s.alert_window_open = true;
    } else if !want && s.alert_window_open {
        s.fx.close_alert = true;
        s.alert_window_open = false;
    }
}

fn show_next_toast(s: &mut TaskHub) {
    // The OLDEST toast is the visible one; newer toasts wait their turn.
    if s.toast_occ_shown.is_some_and(|occ| s.toasts.iter().any(|t| t.occ == occ)) {
        return;
    }
    if let Some(t) = s.toasts.first() {
        let (occ, rule_id) = (t.occ, t.rule_id);
        let (title, body, actions, snooze_mins) = match s.rule(rule_id) {
            Some(r) => (r.title.clone(), r.body.clone(), r.actions.clone(), r.snooze_mins),
            None => (String::new(), String::new(), Vec::new(), 10),
        };
        s.toast_occ_shown = Some(occ);
        s.fx.show_toast = Some(ToastState {
            app: s.app_handle.clone(),
            occ,
            title,
            body,
            actions,
            snooze_mins,
        });
        s.fx.hide_toast = false;
    }
}

fn hide_toast_overlay(s: &mut TaskHub) {
    if s.toast_occ_shown.take().is_some() {
        s.fx.hide_toast = true;
        s.fx.show_toast = None;
    }
}

/// A blocking alert must always be escapable by an explicit action:
/// guarantee Done + Snooze, never Dismiss.
fn blocking_actions(actions: &[ActionKind]) -> Vec<ActionKind> {
    let mut out = vec![ActionKind::Done, ActionKind::Snooze];
    for a in actions {
        if *a != ActionKind::Done && *a != ActionKind::Snooze && *a != ActionKind::Dismiss && !out.contains(a) {
            out.push(*a);
        }
    }
    out
}

fn activate(s: &mut TaskHub, occ: u64, rule_id: u64, scheduled_fire: i64, flags: FireFlags, now: i64) {
    let Some(rule) = s.rule(rule_id).cloned() else { return };
    let style = if flags.escalated { AlertStyle::ModalBlocking } else { rule.style };
    let escalate_at = if !flags.escalated && style == AlertStyle::ModalClosable {
        rule.escalate_after_min.map(|m| now + i64::from(m) * 60)
    } else {
        None
    };
    let cap = i64::from(s.store.settings.hard_cap_min.max(1)) * 60;
    let hardcap_at = (style == AlertStyle::ModalBlocking).then_some(now + cap);
    let break_end = match style {
        AlertStyle::FullscreenBreak { break_secs } => Some(now + i64::from(break_secs)),
        _ => None,
    };
    let actions = if style == AlertStyle::ModalBlocking {
        blocking_actions(&rule.actions)
    } else {
        rule.actions.clone()
    };
    s.foreground = Some(ActiveAlert {
        occ,
        rule_id,
        style,
        scheduled_fire,
        shown_at: now,
        escalate_at,
        hardcap_at,
        break_end,
        escalated: flags.escalated,
        hardcap_used: flags.hardcap_used,
        title: rule.title,
        body: rule.body,
        break_text: rule.break_text,
        actions,
        snooze_mins: rule.snooze_mins.max(1),
    });
    sync_alert_window(s);
}

fn promote_next(s: &mut TaskHub, now: i64) {
    if s.paused {
        return; // queued alerts are held until resume (tick promotes then)
    }
    while s.foreground.is_none() {
        // Lowest rank class first, FIFO within the class.
        let mut best: Option<usize> = None;
        for (i, p) in s.queue.iter().enumerate() {
            if best.is_none_or(|b| p.rank < s.queue[b].rank) {
                best = Some(i);
            }
        }
        let Some(idx) = best else { return };
        let p = s.queue.remove(idx).expect("index checked");
        match s.rule(p.rule_id) {
            Some(r) if r.enabled => {
                activate(s, p.occ, p.rule_id, p.scheduled_fire,
                    FireFlags { escalated: p.escalated, hardcap_used: p.hardcap_used }, now);
            }
            _ => continue, // deleted/disabled while queued: drop silently
        }
    }
}

fn dispatch(s: &mut TaskHub, rule_id: u64, scheduled_fire: i64, flags: FireFlags, occ: Option<u64>, now: i64, off: UtcOffset) {
    let Some(rule) = s.rule(rule_id).cloned() else { return };
    // Occurrence is in flight: no next fire until it resolves.
    if let Some(r) = s.rule_mut(rule_id) {
        r.next_fire_at = None;
    }
    s.mark_dirty();
    let occ = match occ {
        Some(o) => o,
        None => {
            let o = s.next_occ;
            s.next_occ += 1;
            o
        }
    };
    let style = if flags.escalated { AlertStyle::ModalBlocking } else { rule.style };
    match style {
        AlertStyle::OsNotification => {
            s.fx.post_notify.push((occ, rule.title.clone(), rule.body.clone()));
            let esc = rule.escalate_after_min.map(|m| now + i64::from(m) * 60);
            s.unresolved.push(Unresolved {
                occ,
                rule_id,
                scheduled_fire,
                resolve_at: esc.unwrap_or(now + 60),
                escalate_at: esc,
            });
        }
        AlertStyle::ToastPopup { auto_hide_secs } => {
            if s.toasts.len() >= 3 {
                // Oldest dropped: resolves Ignored, cadence preserved.
                let old = s.toasts.remove(0);
                let was_shown = s.toast_occ_shown == Some(old.occ);
                finish(s, old.rule_id, Outcome::Ignored, old.scheduled_fire, now, off);
                if was_shown {
                    hide_toast_overlay(s);
                }
            }
            let esc = rule.escalate_after_min.map(|m| now + i64::from(m) * 60);
            s.toasts.push(ActiveToast {
                occ,
                rule_id,
                scheduled_fire,
                expires_at: now + i64::from(auto_hide_secs.max(1)),
                escalate_at: esc,
            });
            show_next_toast(s);
        }
        _ => {
            if s.foreground.is_none() {
                activate(s, occ, rule_id, scheduled_fire, flags, now);
            } else if !s.queue.iter().any(|p| p.rule_id == rule_id) {
                let rank = if flags.escalated {
                    0
                } else {
                    match style {
                        AlertStyle::ModalBlocking | AlertStyle::FullscreenBreak { .. } => 1,
                        _ => 2,
                    }
                };
                s.queue.push_back(PendingFire {
                    occ, rule_id, scheduled_fire,
                    escalated: flags.escalated, hardcap_used: flags.hardcap_used, rank,
                });
            }
        }
    }
}

fn push_snooze(s: &mut TaskHub, occ: u64, rule_id: u64, escalated: bool, hardcap_used: bool, snooze_mins: u32, now: i64) {
    if occ == 0 {
        return; // surface preview: never touches rules, timers, or history
    }
    let at = now + i64::from(snooze_mins.max(1)) * 60;
    s.snooze_timers.retain(|t| t.rule_id != rule_id);
    s.snooze_timers.push(SnoozeTimer { at, occ, rule_id, escalated, hardcap_used });
    // Reflect the snoozed refire as the rule's next fire (display + deadlines agree).
    if let Some(r) = s.rule_mut(rule_id) {
        r.next_fire_at = Some(at);
    }
    record(s, rule_id, Outcome::Snoozed, now);
}

pub fn resolve_active(s: &mut TaskHub, occ: u64, action: ResolveAction, now: i64, off: UtcOffset) -> bool {
    let fg = match &s.foreground {
        Some(f) if f.occ == occ => f.clone(),
        _ => return false,
    };
    if occ == 0 {
        // Preview occurrence: dismissing it never touches rules/history.
        s.foreground = None;
        promote_next(s, now);
        sync_alert_window(s);
        return true;
    }
    match action {
        ResolveAction::Snooze => {
            if !fg.actions.contains(&ActionKind::Snooze) {
                return false;
            }
            s.foreground = None;
            push_snooze(s, occ, fg.rule_id, fg.escalated, fg.hardcap_used, fg.snooze_mins, now);
            promote_next(s, now);
            sync_alert_window(s);
            true
        }
        ResolveAction::Outcome(Outcome::Snoozed) => false,
        ResolveAction::Outcome(Outcome::Dismissed) if fg.style == AlertStyle::ModalBlocking => false,
        ResolveAction::Outcome(outcome) => {
            s.foreground = None;
            finish(s, fg.rule_id, outcome, fg.scheduled_fire, now, off);
            promote_next(s, now);
            sync_alert_window(s);
            true
        }
    }
}

pub fn resolve_toast(s: &mut TaskHub, occ: u64, action: ResolveAction, now: i64, off: UtcOffset) -> bool {
    let Some(idx) = s.toasts.iter().position(|t| t.occ == occ) else { return false };
    let t = s.toasts[idx].clone();
    let (actions, snooze_mins) = match s.rule(t.rule_id) {
        Some(r) => (r.actions.clone(), r.snooze_mins),
        None => (vec![ActionKind::Done], 10),
    };
    let was_shown = s.toast_occ_shown == Some(occ);
    match action {
        ResolveAction::Snooze => {
            if !actions.contains(&ActionKind::Snooze) {
                return false;
            }
            s.toasts.remove(idx);
            push_snooze(s, occ, t.rule_id, false, false, snooze_mins, now);
        }
        ResolveAction::Outcome(Outcome::Snoozed) => return false,
        ResolveAction::Outcome(outcome) => {
            s.toasts.remove(idx);
            finish(s, t.rule_id, outcome, t.scheduled_fire, now, off);
        }
    }
    if was_shown {
        hide_toast_overlay(s);
        show_next_toast(s);
    }
    true
}

pub fn resolve_unresolved(s: &mut TaskHub, occ: u64, action: ResolveAction, now: i64, off: UtcOffset) -> bool {
    let Some(idx) = s.unresolved.iter().position(|u| u.occ == occ) else { return false };
    let u = s.unresolved[idx].clone();
    match action {
        ResolveAction::Snooze => {
            let snooze_mins = s.rule(u.rule_id).map(|r| r.snooze_mins).unwrap_or(10);
            s.unresolved.remove(idx);
            push_snooze(s, occ, u.rule_id, false, false, snooze_mins, now);
            true
        }
        ResolveAction::Outcome(Outcome::Snoozed) => false,
        ResolveAction::Outcome(outcome) => {
            s.unresolved.remove(idx);
            finish(s, u.rule_id, outcome, u.scheduled_fire, now, off);
            true
        }
    }
}

/// Advance all timers/state to `now`. Returns true if anything changed.
pub fn tick(s: &mut TaskHub, now: i64, off: UtcOffset) -> bool {
    let mut changed = false;

    if !s.paused {
        // Snooze refires first (they carry their occurrence identity).
        let mut due_timers: Vec<SnoozeTimer> = Vec::new();
        s.snooze_timers.retain(|t| {
            if t.at <= now {
                due_timers.push(t.clone());
                false
            } else {
                true
            }
        });
        due_timers.sort_by_key(|t| t.at);
        for t in due_timers {
            if matches!(s.rule(t.rule_id), Some(r) if r.enabled) {
                dispatch(s, t.rule_id, t.at,
                    FireFlags { escalated: t.escalated, hardcap_used: t.hardcap_used },
                    Some(t.occ), now, off);
                changed = true;
            }
        }

        // Due rules, oldest first, each at most once per tick.
        let mut due: Vec<(i64, u64)> = s.store.rules.iter()
            .filter(|r| r.enabled && r.next_fire_at.is_some_and(|n| n <= now))
            .map(|r| (r.next_fire_at.unwrap_or(i64::MAX), r.id))
            .collect();
        due.sort();
        for (nf, id) in due {
            let Some(rule) = s.rule(id).cloned() else { continue };
            if rule.next_fire_at != Some(nf) {
                continue; // already dispatched via snooze this tick
            }
            if s.store.settings.catch_up == CatchUp::SkipMissedRituals
                && rule.kind == Kind::Ritual
                && nf < now
            {
                if let Some(r) = s.rule_mut(id) {
                    schedule_next(r, now, off);
                }
                s.mark_dirty();
                changed = true;
                continue;
            }
            dispatch(s, id, nf, FireFlags::default(), None, now, off);
            changed = true;
        }
    }

    // Toasts: escalation beats expiry; expiry resolves Ignored.
    let toast_occs: Vec<u64> = s.toasts.iter().map(|t| t.occ).collect();
    for occ in toast_occs {
        let Some(idx) = s.toasts.iter().position(|t| t.occ == occ) else { continue };
        let t = s.toasts[idx].clone();
        if t.escalate_at.is_some_and(|e| e <= now) {
            let was_shown = s.toast_occ_shown == Some(occ);
            s.toasts.remove(idx);
            if was_shown {
                hide_toast_overlay(s);
            }
            dispatch(s, t.rule_id, t.scheduled_fire,
                FireFlags { escalated: true, hardcap_used: false }, Some(occ), now, off);
            changed = true;
        } else if t.expires_at <= now && t.escalate_at.is_some_and(|e| e > now) {
            // Toast gone but escalation still pending: park in unresolved
            // (like an OS notification) instead of resolving Ignored.
            let was_shown = s.toast_occ_shown == Some(occ);
            s.toasts.remove(idx);
            let esc = t.escalate_at.expect("checked above");
            s.unresolved.push(Unresolved {
                occ, rule_id: t.rule_id, scheduled_fire: t.scheduled_fire,
                resolve_at: esc, escalate_at: Some(esc),
            });
            if was_shown {
                hide_toast_overlay(s);
                show_next_toast(s);
            }
            changed = true;
        } else if t.expires_at <= now {
            let was_shown = s.toast_occ_shown == Some(occ);
            s.toasts.remove(idx);
            finish(s, t.rule_id, Outcome::Ignored, t.scheduled_fire, now, off);
            if was_shown {
                hide_toast_overlay(s);
                show_next_toast(s);
            }
            changed = true;
        }
    }

    // Unresolved (OS notification / hidden toast awaiting escalation).
    let un_occs: Vec<u64> = s.unresolved.iter().map(|u| u.occ).collect();
    for occ in un_occs {
        let Some(idx) = s.unresolved.iter().position(|u| u.occ == occ) else { continue };
        let u = s.unresolved[idx].clone();
        if u.escalate_at.is_some_and(|e| e <= now) {
            s.unresolved.remove(idx);
            dispatch(s, u.rule_id, u.scheduled_fire,
                FireFlags { escalated: true, hardcap_used: false }, Some(occ), now, off);
            changed = true;
        } else if u.resolve_at <= now {
            s.unresolved.remove(idx);
            finish(s, u.rule_id, Outcome::Ignored, u.scheduled_fire, now, off);
            changed = true;
        }
    }

    // Foreground timers.
    if let Some(fg) = s.foreground.clone() {
        if fg.break_end.is_some_and(|e| e <= now) {
            changed = resolve_active(s, fg.occ, ResolveAction::Outcome(Outcome::Done), now, off) || changed;
        } else if fg.style == AlertStyle::ModalClosable
            && !fg.escalated
            && fg.escalate_at.is_some_and(|e| e <= now)
        {
            let cap = i64::from(s.store.settings.hard_cap_min.max(1)) * 60;
            if let Some(f) = &mut s.foreground {
                f.style = AlertStyle::ModalBlocking;
                f.actions = blocking_actions(&f.actions);
                f.escalated = true;
                f.escalate_at = None;
                f.hardcap_at = Some(now + cap);
                f.shown_at = now;
            }
            changed = true;
        } else if fg.style == AlertStyle::ModalBlocking
            && fg.hardcap_at.is_some_and(|h| h <= now)
        {
            if fg.hardcap_used {
                changed = resolve_active(s, fg.occ, ResolveAction::Outcome(Outcome::Skipped), now, off) || changed;
            } else {
                let (occ, rule_id, snooze_mins) = (fg.occ, fg.rule_id, fg.snooze_mins);
                s.foreground = None;
                push_snooze(s, occ, rule_id, true, true, snooze_mins, now);
                promote_next(s, now);
                sync_alert_window(s);
                changed = true;
            }
        }
    }

    promote_next(s, now);
    sync_alert_window(s);
    changed
}

/// Every unix time the scheduler thread must wake for; empty while paused.
pub fn deadlines(s: &TaskHub) -> Vec<i64> {
    if s.paused {
        // New firings are held, but timers for already-visible alerts
        // (hard cap, break end, escalation, toast expiry) keep running.
        let mut out: Vec<i64> = Vec::new();
        for t in &s.toasts {
            out.push(t.expires_at);
            if let Some(e) = t.escalate_at { out.push(e); }
        }
        for u in &s.unresolved {
            out.push(u.resolve_at);
            if let Some(e) = u.escalate_at { out.push(e); }
        }
        if let Some(fg) = &s.foreground {
            if let Some(e) = fg.escalate_at { out.push(e); }
            if let Some(h) = fg.hardcap_at { out.push(h); }
            if let Some(b) = fg.break_end {
                out.push(b);
                out.push(now_unix() + 1);
            }
        }
        return out;
    }
    let mut out: Vec<i64> = Vec::new();
    for r in &s.store.rules {
        if r.enabled {
            if let Some(n) = r.next_fire_at {
                out.push(n);
            }
        }
    }
    out.extend(s.snooze_timers.iter().map(|t| t.at));
    for t in &s.toasts {
        out.push(t.expires_at);
        if let Some(e) = t.escalate_at {
            out.push(e);
        }
    }
    for u in &s.unresolved {
        out.push(u.resolve_at);
        if let Some(e) = u.escalate_at {
            out.push(e);
        }
    }
    if let Some(fg) = &s.foreground {
        if let Some(e) = fg.escalate_at {
            out.push(e);
        }
        if let Some(h) = fg.hardcap_at {
            out.push(h);
        }
        if let Some(b) = fg.break_end {
            out.push(b);
            out.push(now_unix() + 1); // countdown refresh while the break is on screen
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::TaskHub;
    use crate::store::{CatchUp, Store};
    use std::collections::VecDeque;
    use std::path::PathBuf;

    const T: i64 = 1_700_000_000;
    const OFF: UtcOffset = UtcOffset::UTC;

    fn mk(id: u64, kind: Kind, trigger: Trigger, style: AlertStyle, next: Option<i64>) -> AlertRule {
        AlertRule {
            id,
            title: format!("rule-{id}"),
            body: "body".into(),
            kind,
            trigger,
            style,
            actions: vec![ActionKind::Done, ActionKind::Snooze, ActionKind::Dismiss],
            snooze_mins: 10,
            escalate_after_min: None,
            break_text: "break".into(),
            enabled: true,
            done: false,
            created_at: T - 10_000,
            next_fire_at: next,
        }
    }

    fn hub(rules: Vec<AlertRule>) -> TaskHub {
        let mut store = Store::default_with_presets(T);
        store.rules = rules;
        store.history = VecDeque::new();
        TaskHub::new(store, PathBuf::from("unused.json"))
    }

    #[test]
    fn os_notification_fires_once_and_resolves_ignored_after_grace() {
        let r = mk(1, Kind::Reminder, Trigger::At(T - 10), AlertStyle::OsNotification, Some(T - 10));
        let mut s = hub(vec![r]);
        assert!(tick(&mut s, T, OFF));
        assert_eq!(s.fx.post_notify.len(), 1);
        assert_eq!(s.unresolved.len(), 1);
        tick(&mut s, T + 30, OFF);
        assert_eq!(s.fx.post_notify.len(), 1, "no duplicate fire");
        tick(&mut s, T + 61, OFF);
        assert!(s.unresolved.is_empty());
        assert!(!s.store.rules[0].enabled, "one-time ignored disables");
        assert_eq!(s.store.history.back().unwrap().outcome, Outcome::Ignored);
    }

    #[test]
    fn toast_expiry_ignores_and_reschedules_ritual_from_scheduled() {
        let r = mk(1, Kind::Ritual, Trigger::Every { minutes: 20, anchor: T - 1200 },
            AlertStyle::ToastPopup { auto_hide_secs: 8 }, Some(T));
        let mut s = hub(vec![r]);
        tick(&mut s, T, OFF);
        assert_eq!(s.toasts.len(), 1);
        tick(&mut s, T + 9, OFF);
        assert!(s.toasts.is_empty());
        assert_eq!(s.store.rules[0].next_fire_at, Some(T + 1200));
        assert_eq!(s.store.history.back().unwrap().outcome, Outcome::Ignored);
    }

    #[test]
    fn toast_escalates_to_blocking_and_blocking_ignores_dismiss() {
        let mut r = mk(1, Kind::Ritual, Trigger::Every { minutes: 20, anchor: T - 1200 },
            AlertStyle::ToastPopup { auto_hide_secs: 8 }, Some(T));
        r.escalate_after_min = Some(1);
        r.actions = vec![ActionKind::Done, ActionKind::Snooze];
        let mut s = hub(vec![r]);
        tick(&mut s, T, OFF);
        assert_eq!(s.toasts.len(), 1);
        tick(&mut s, T + 61, OFF);
        assert!(s.toasts.is_empty());
        let fg = s.foreground.as_ref().expect("escalated foreground");
        assert_eq!(fg.style, AlertStyle::ModalBlocking);
        assert!(fg.escalated);
        let occ = fg.occ;
        assert!(!resolve_active(&mut s, occ, ResolveAction::Outcome(Outcome::Dismissed), T + 62, OFF),
            "blocking dismiss must be a no-op");
        assert!(s.foreground.is_some());
        assert!(resolve_active(&mut s, occ, ResolveAction::Outcome(Outcome::Done), T + 120, OFF));
        assert!(s.foreground.is_none());
        assert_eq!(s.store.rules[0].next_fire_at, Some(T + 120 + 1200), "ritual Done rebases to completion");
    }

    #[test]
    fn hard_cap_auto_snoozes_once_then_skips() {
        let r = mk(1, Kind::Reminder, Trigger::At(T), AlertStyle::ModalBlocking, Some(T));
        let mut s = hub(vec![r]);
        tick(&mut s, T, OFF);
        assert!(s.foreground.is_some());
        tick(&mut s, T + 601, OFF);
        assert!(s.foreground.is_none(), "hard cap snoozes");
        assert_eq!(s.snooze_timers.len(), 1);
        let at = s.snooze_timers[0].at;
        assert_eq!(at, T + 601 + 600);
        tick(&mut s, at, OFF);
        let fg = s.foreground.as_ref().expect("refired after auto-snooze");
        assert!(fg.hardcap_used);
        tick(&mut s, at + 601, OFF);
        assert!(s.foreground.is_none());
        assert!(!s.store.rules[0].enabled);
        assert_eq!(s.store.history.back().unwrap().outcome, Outcome::Skipped);
    }

    #[test]
    fn overlapping_foreground_alerts_queue_without_duplication() {
        let a = mk(1, Kind::Reminder, Trigger::At(T), AlertStyle::ModalBlocking, Some(T));
        let b = mk(2, Kind::Task, Trigger::At(T), AlertStyle::ModalClosable, Some(T));
        let mut s = hub(vec![a, b]);
        tick(&mut s, T, OFF);
        assert_eq!(s.foreground.as_ref().unwrap().rule_id, 1);
        assert_eq!(s.queue.len(), 1);
        assert_eq!(s.queue[0].rule_id, 2);
        tick(&mut s, T + 5, OFF);
        assert_eq!(s.queue.len(), 1, "queued rule must not duplicate");
        let occ_a = s.foreground.as_ref().unwrap().occ;
        assert!(resolve_active(&mut s, occ_a, ResolveAction::Outcome(Outcome::Done), T + 10, OFF));
        assert_eq!(s.foreground.as_ref().unwrap().rule_id, 2, "next queued shows");
        assert!(s.store.rules[1].done == false);
    }

    #[test]
    fn paused_holds_firing_and_resume_fires_once() {
        let r = mk(1, Kind::Reminder, Trigger::At(T), AlertStyle::OsNotification, Some(T));
        let mut s = hub(vec![r]);
        s.paused = true;
        tick(&mut s, T + 10_000, OFF);
        assert!(s.fx.post_notify.is_empty());
        assert!(deadlines(&s).is_empty());
        s.paused = false;
        tick(&mut s, T + 10_000, OFF);
        assert_eq!(s.fx.post_notify.len(), 1);
        tick(&mut s, T + 10_000, OFF);
        assert_eq!(s.fx.post_notify.len(), 1, "resume must not burst");
    }

    #[test]
    fn snooze_measures_from_press_and_is_repeatable() {
        let mut r = mk(1, Kind::Ritual, Trigger::Every { minutes: 20, anchor: T - 1200 },
            AlertStyle::ModalClosable, Some(T));
        r.snooze_mins = 5;
        let mut s = hub(vec![r]);
        tick(&mut s, T, OFF);
        let occ = s.foreground.as_ref().unwrap().occ;
        assert!(resolve_active(&mut s, occ, ResolveAction::Snooze, T + 30, OFF));
        assert!(s.foreground.is_none());
        assert_eq!(s.snooze_timers[0].at, T + 330);
        tick(&mut s, T + 330, OFF);
        let occ2 = s.foreground.as_ref().unwrap().occ;
        assert!(resolve_active(&mut s, occ2, ResolveAction::Snooze, T + 340, OFF));
        assert_eq!(s.snooze_timers[0].at, T + 640);
        tick(&mut s, T + 640, OFF);
        let occ3 = s.foreground.as_ref().unwrap().occ;
        assert!(resolve_active(&mut s, occ3, ResolveAction::Outcome(Outcome::Done), T + 650, OFF));
        assert_eq!(s.store.rules[0].next_fire_at, Some(T + 650 + 1200));
        let snoozed = s.store.history.iter().filter(|e| e.outcome == Outcome::Snoozed).count();
        assert_eq!(snoozed, 2);
    }

    #[test]
    fn skip_missed_rituals_skips_past_cycles() {
        let r = mk(1, Kind::Ritual, Trigger::Every { minutes: 20, anchor: T - 3600 },
            AlertStyle::ToastPopup { auto_hide_secs: 8 }, Some(T - 2400));
        let mut s = hub(vec![r]);
        s.store.settings.catch_up = CatchUp::SkipMissedRituals;
        tick(&mut s, T, OFF);
        assert!(s.toasts.is_empty(), "missed cycles skipped");
        assert_eq!(s.store.rules[0].next_fire_at, Some(T), "next regular slot is now");
    }

    #[test]
    fn break_expiry_counts_as_done() {
        let r = mk(1, Kind::Ritual, Trigger::Every { minutes: 20, anchor: T - 1200 },
            AlertStyle::FullscreenBreak { break_secs: 20 }, Some(T));
        let mut s = hub(vec![r]);
        tick(&mut s, T, OFF);
        let fg = s.foreground.as_ref().unwrap();
        assert_eq!(fg.break_end, Some(T + 20));
        tick(&mut s, T + 21, OFF);
        assert!(s.foreground.is_none());
        assert_eq!(s.store.history.back().unwrap().outcome, Outcome::Done);
        assert_eq!(s.store.rules[0].next_fire_at, Some(T + 21 + 1200));
    }

    #[test]
    fn os_escalation_guarantees_blocking_actions() {
        let mut r = mk(1, Kind::Reminder, Trigger::At(T), AlertStyle::OsNotification, Some(T));
        r.escalate_after_min = Some(1);
        r.actions = vec![]; // editor clears actions for OS notifications
        let mut s = hub(vec![r]);
        tick(&mut s, T, OFF);
        tick(&mut s, T + 61, OFF);
        let fg = s.foreground.as_ref().expect("escalated blocking");
        assert_eq!(fg.style, AlertStyle::ModalBlocking);
        assert!(fg.actions.contains(&ActionKind::Done), "blocking must offer Done: {:?}", fg.actions);
        assert!(fg.actions.contains(&ActionKind::Snooze), "blocking must offer Snooze");
        assert!(!fg.actions.contains(&ActionKind::Dismiss));
    }

    #[test]
    fn closable_dismiss_only_escalation_gains_done() {
        let mut r = mk(1, Kind::Reminder, Trigger::At(T), AlertStyle::ModalClosable, Some(T));
        r.escalate_after_min = Some(1);
        r.actions = vec![ActionKind::Dismiss];
        let mut s = hub(vec![r]);
        tick(&mut s, T, OFF);
        tick(&mut s, T + 61, OFF);
        let fg = s.foreground.as_ref().expect("escalated blocking");
        assert_eq!(fg.style, AlertStyle::ModalBlocking);
        assert!(fg.actions.contains(&ActionKind::Done));
        assert!(!fg.actions.contains(&ActionKind::Dismiss));
    }

    #[test]
    fn toast_escalation_survives_expiry_tick() {
        let mut r = mk(1, Kind::Ritual, Trigger::Every { minutes: 20, anchor: T - 1200 },
            AlertStyle::ToastPopup { auto_hide_secs: 8 }, Some(T));
        r.escalate_after_min = Some(1);
        r.actions = vec![ActionKind::Done, ActionKind::Snooze];
        let mut s = hub(vec![r]);
        tick(&mut s, T, OFF);
        assert_eq!(s.toasts.len(), 1);
        tick(&mut s, T + 9, OFF); // expiry tick BEFORE the escalation deadline
        assert!(s.toasts.is_empty());
        assert_eq!(s.unresolved.len(), 1, "expired toast with pending escalation stays unresolved");
        assert!(s.store.history.is_empty(), "occurrence must not resolve Ignored yet");
        tick(&mut s, T + 61, OFF);
        let fg = s.foreground.as_ref().expect("escalated after expiry");
        assert_eq!(fg.style, AlertStyle::ModalBlocking);
    }

    #[test]
    fn paused_visible_hardcap_still_fires() {
        let r = mk(1, Kind::Reminder, Trigger::At(T), AlertStyle::ModalBlocking, Some(T));
        let mut s = hub(vec![r]);
        tick(&mut s, T, OFF);
        assert!(s.foreground.is_some());
        s.paused = true;
        assert!(deadlines(&s).contains(&(T + 600)), "visible hard-cap deadline stays armed while paused: {:?}", deadlines(&s));
        tick(&mut s, T + 601, OFF);
        assert!(s.foreground.is_none(), "hard cap auto-snoozes even while paused");
        assert_eq!(s.snooze_timers.len(), 1);
    }

    #[test]
    fn paused_done_does_not_promote_queued() {
        let a = mk(1, Kind::Reminder, Trigger::At(T), AlertStyle::ModalBlocking, Some(T));
        let b = mk(2, Kind::Reminder, Trigger::At(T), AlertStyle::ModalClosable, Some(T));
        let mut s = hub(vec![a, b]);
        tick(&mut s, T, OFF);
        let occ_a = s.foreground.as_ref().unwrap().occ;
        s.paused = true;
        assert!(resolve_active(&mut s, occ_a, ResolveAction::Outcome(Outcome::Done), T + 10, OFF));
        assert!(s.foreground.is_none(), "queued alert held while paused");
        assert_eq!(s.queue.len(), 1);
        s.paused = false;
        tick(&mut s, T + 11, OFF);
        assert_eq!(s.foreground.as_ref().unwrap().rule_id, 2, "promotes on resume");
    }

    #[test]
    fn toast_stack_shows_oldest_first() {
        let mk_toast = |id: u64| mk(id, Kind::Ritual, Trigger::Every { minutes: 60, anchor: T - 3600 },
            AlertStyle::ToastPopup { auto_hide_secs: 60 }, Some(T));
        let mut s = hub(vec![mk_toast(1), mk_toast(2), mk_toast(3)]);
        tick(&mut s, T, OFF);
        assert_eq!(s.toasts.len(), 3);
        let first = s.toasts[0].occ;
        let second = s.toasts[1].occ;
        assert_eq!(s.fx.show_toast.as_ref().unwrap().occ, first, "oldest toast visible first");
        s.fx = crate::alert::TickFx::default();
        assert!(resolve_toast(&mut s, first, ResolveAction::Outcome(Outcome::Done), T + 1, OFF));
        assert_eq!(s.fx.show_toast.as_ref().unwrap().occ, second, "next oldest shown after resolve");
    }

    #[test]
    fn queue_blocking_before_closable() {
        let a = mk(1, Kind::Reminder, Trigger::At(T), AlertStyle::ModalClosable, Some(T));
        let b = mk(2, Kind::Reminder, Trigger::At(T), AlertStyle::ModalClosable, Some(T));
        let c = mk(3, Kind::Reminder, Trigger::At(T), AlertStyle::ModalBlocking, Some(T));
        let mut s = hub(vec![a, b, c]);
        tick(&mut s, T, OFF);
        assert_eq!(s.foreground.as_ref().unwrap().rule_id, 1);
        assert_eq!(s.queue.len(), 2);
        let occ_a = s.foreground.as_ref().unwrap().occ;
        assert!(resolve_active(&mut s, occ_a, ResolveAction::Outcome(Outcome::Done), T + 1, OFF));
        assert_eq!(s.foreground.as_ref().unwrap().rule_id, 3, "blocking jumps closable queue");
        let occ_c = s.foreground.as_ref().unwrap().occ;
        assert!(resolve_active(&mut s, occ_c, ResolveAction::Outcome(Outcome::Done), T + 2, OFF));
        assert_eq!(s.foreground.as_ref().unwrap().rule_id, 2);
    }

    #[test]
    fn idle_tick_reports_no_change() {
        let r = mk(1, Kind::Reminder, Trigger::At(T + 3600), AlertStyle::ModalClosable, Some(T + 3600));
        let mut s = hub(vec![r]);
        assert!(!tick(&mut s, T, OFF));
    }
}

//! Main window: header with next-up, Rules (list + editor) / History /
//! Settings tabs. Dark Rune settings aesthetic (tok::Theme, springs).

use crate::alert::tick;
use crate::model::*;
use crate::state::{Tab, TaskHub};
use crate::store::CatchUp;
use crate::ui_editor::{Draft, WEEKDAYS, editor_view};
use rune::tok::{self, Theme, motion, radius, type_};
use rune::{Cx, El, ScrollSpec, col, el, row, text};

pub(crate) fn switch_el<F: Fn(&mut TaskHub) + 'static>(key: &str, label: &str, on: bool, t: Theme, f: F) -> El {
    let (w, h, k) = (38.0, 22.0, 18.0);
    let inset = (h - k) / 2.0;
    el().key(key.to_string())
        .role("switch")
        .label(label.to_string())
        .checked(on)
        .focusable(true)
        .size(w, h)
        .radius(h / 2.0)
        .fill(if on { tok::accent(0, true) } else { t.control_off })
        .motion(motion::SNAPPY)
        .on_press(f)
        .child(el().key("knob")
            .size(k, k)
            .absolute(if on { w - k - inset } else { inset }, inset)
            .radius(k / 2.0)
            .fill(t.knob))
}

fn kind_color(kind: Kind) -> rune::Color {
    match kind {
        Kind::Reminder => rune::Color { r: 0.35, g: 0.65, b: 1.0, a: 1.0 },
        Kind::Task => rune::Color { r: 0.45, g: 0.9, b: 0.55, a: 1.0 },
        Kind::Ritual => rune::Color { r: 1.0, g: 0.75, b: 0.3, a: 1.0 },
    }
}

pub fn trigger_summary(r: &AlertRule, now: i64, off: time::UtcOffset) -> String {
    match r.trigger {
        Trigger::At(t) => {
            if t <= now {
                format!("Once {} (now)", fmt_hm(t, off))
            } else {
                format!("Once {}", fmt_hm(t, off))
            }
        }
        Trigger::AfterSecs { .. } => "Once".into(),
        Trigger::Every { minutes, .. } => format!("Every {minutes} min"),
        Trigger::DailyAt { hour, minute } => format!("Daily {hour:02}:{minute:02}"),
        Trigger::WeeklyAt { weekday, hour, minute } => {
            format!("{} {hour:02}:{minute:02}", WEEKDAYS[(weekday % 7) as usize])
        }
    }
}

fn style_label(style: AlertStyle) -> &'static str {
    match style {
        AlertStyle::OsNotification => "OS notif",
        AlertStyle::ToastPopup { .. } => "Popup",
        AlertStyle::ModalClosable => "Modal",
        AlertStyle::ModalBlocking => "Blocking",
        AlertStyle::FullscreenBreak { .. } => "Break",
    }
}

pub fn next_up_label(s: &TaskHub, now: i64, off: time::UtcOffset) -> String {
    if s.paused {
        return "Paused — alerts held".into();
    }
    let mut best: Option<(i64, String)> = None;
    for r in &s.store.rules {
        if r.enabled {
            if let Some(n) = r.next_fire_at {
                if best.as_ref().is_none_or(|(bt, _)| n < *bt) {
                    best = Some((n, r.title.clone()));
                }
            }
        }
    }
    match best {
        Some((n, title)) => {
            if n <= now {
                format!("Due now · {title}")
            } else if n - now < 12 * 3600 && local_day_start(n, off) == local_day_start(now, off) {
                format!("Next up {} · {title}", fmt_hm(n, off))
            } else {
                format!("Next up {} · {title}", fmt_hm(n, off))
            }
        }
        None => "Nothing scheduled".into(),
    }
}

fn tab_btn(key: &str, label: &str, selected: bool, t: Theme, tab: Tab) -> El {
    el().key(key.to_string())
        .role("segment")
        .label(label.to_string())
        .checked(selected)
        .focusable(true)
        .px(10.0)
        .py(5.0)
        .center()
        .radius(radius::SM)
        .fill(if selected { t.control_track } else { rune::Color::TRANSPARENT })
        .hover(t.hover)
        .on_press(move |s: &mut TaskHub| s.tab = tab)
        .child(text(label.to_string()).font(type_::LABEL)
            .color(if selected { t.text } else { t.text_secondary }))
}

fn rules_tab(s: &TaskHub, t: Theme, now: i64, off: time::UtcOffset) -> El {
    let mut list = col().key("list").gap(6.0).w(300.0);
    if s.store.rules.is_empty() {
        list = list.child(text("No rules yet. Press + New.")
            .font(type_::BODY).color(t.text_secondary));
    }
    for r in &s.store.rules {
        let id = r.id;
        let selected = s.draft.as_ref().is_some_and(|d| d.editing == Some(id));
        let dot = el().size(9.0, 9.0).radius(4.5).fill(kind_color(r.kind));
        let texts = col().gap(1.0).grow(1.0)
            .child(text(r.title.clone()).font(type_::BODY)
                .color(if r.done || !r.enabled { t.text_secondary } else { t.text })
                .truncate())
            .child(text(format!("{} · {}", trigger_summary(r, now, off), style_label(r.style)))
                .font(type_::LABEL).color(t.text_secondary));
        let toggle = switch_el(&format!("enable-{id}"), "Enabled", r.enabled, t, move |s: &mut TaskHub| {
            let now = now_unix();
            let off = local_offset();
            if let Some(rule) = s.rule_mut(id) {
                rule.enabled = !rule.enabled;
                if rule.enabled {
                    rule.done = false;
                    match rule.trigger {
                        Trigger::At(t) if t <= now => rule.next_fire_at = Some(now),
                        Trigger::AfterSecs { secs, .. } => {
                            // Rebase: re-enabling a completed After rule restarts its delay.
                            rule.trigger = Trigger::AfterSecs { secs, created: now };
                            rule.next_fire_at = Some(now + i64::from(secs));
                        }
                        Trigger::Every { .. } => {
                            if let Trigger::Every { anchor, .. } = &mut rule.trigger {
                                *anchor = now;
                            }
                            schedule_next(rule, now, off);
                        }
                        _ => schedule_next(rule, now, off),
                    }
                } else {
                    rule.next_fire_at = None;
                }
            }
            s.mark_dirty();
            tick(s, now, off);
        });
        let row_el = row().key(format!("rule-{id}"))
            .w_full()
            .px(12.0)
            .py(9.0)
            .gap(10.0)
            .center_y()
            .radius(radius::SM)
            .fill(if selected { t.control_track } else { t.card })
            .hover(t.hover)
            .focusable(true)
            .on_press(move |s: &mut TaskHub| {
                if let Some(r) = s.rule(id).cloned() {
                    let off = local_offset();
                    s.draft = Some(Draft::from_rule(&r, off));
                }
            })
            .child(dot)
            .child(texts)
            .child(toggle);
        list = list.child(row_el);
    }
    let list_scrolled = list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0);

    let right = match &s.draft {
        Some(_) => editor_view(s, t),
        None => el().grow(1.0).center()
            .child(text("Pick a rule, or press + New to create one.")
                .font(type_::BODY).color(t.text_secondary)),
    };

    row().key("rules").w_full().grow(1.0).min_h(0.0).gap(12.0)
        .child(list_scrolled)
        .child(right)
}

fn history_tab(s: &TaskHub, t: Theme, off: time::UtcOffset) -> El {
    let mut list = col().key("history").gap(6.0).w_full();
    if s.store.history.is_empty() {
        list = list.child(text("Nothing fired yet.").font(type_::BODY).color(t.text_secondary));
    }
    for ev in s.store.history.iter().rev().take(80) {
        let outcome = match ev.outcome {
            Outcome::Done => "Done",
            Outcome::Dismissed => "Dismissed",
            Outcome::Ignored => "Ignored",
            Outcome::Skipped => "Skipped",
            Outcome::Snoozed => "Snoozed",
        };
        list = list.child(row().key(format!("hist-{}", ev.at))
            .w_full().px(12.0).py(8.0).gap(10.0).center_y()
            .radius(radius::SM).fill(t.card)
            .child(text(fmt_hm(ev.at, off)).font(type_::LABEL).color(t.text_secondary))
            .child(text(ev.title.clone()).font(type_::BODY).color(t.text).grow(1.0))
            .child(text(outcome).font(type_::LABEL).color(t.text_secondary)));
    }
    list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0)
}

fn stepper_row(key_prefix: &str, label: &str, value: u32, unit: &str, t: Theme,
               dec: fn(&mut TaskHub), inc: fn(&mut TaskHub)) -> El {
    row().key(format!("{key_prefix}-row")).gap(10.0).center_y()
        .child(text(label.to_string()).font(type_::BODY).color(t.text).grow(1.0))
        .child(text("-").key(format!("{key_prefix}-dec")).font(type_::TITLE).color(t.text_secondary)
            .on_press(dec))
        .child(text(format!("{value} {unit}")).key(format!("{key_prefix}-value"))
            .font(type_::BODY).color(t.text))
        .child(text("+").key(format!("{key_prefix}-inc")).font(type_::TITLE).color(t.text_secondary)
            .on_press(inc))
}

fn settings_tab(s: &TaskHub, t: Theme) -> El {
    let st = &s.store.settings;
    col().key("settings").w_full().gap(14.0).padding(4.0)
        .child(row().w_full().justify_between().center_y()
            .child(text("Launch at login").font(type_::BODY).color(t.text))
            .child(switch_el("set-login", "Launch at login", st.launch_at_login, t, |s: &mut TaskHub| {
                s.store.settings.launch_at_login = !s.store.settings.launch_at_login;
                s.mark_dirty();
                let want = s.store.settings.launch_at_login;
                crate::apply_launch_at_login(s.app_handle.clone(), want);
            })))
        .child(row().w_full().justify_between().center_y()
            .child(text("Pause all alerts").font(type_::BODY).color(t.text))
            .child(switch_el("pause-all", "Pause all", s.paused, t, |s: &mut TaskHub| {
                s.paused = !s.paused;
                s.fx.tray_dirty = true;
            })))
        .child(col().gap(6.0)
            .child(text("Missed while asleep / paused").font(type_::BODY).color(t.text))
            .child(row().gap(6.0)
                .child(el().key("catch-fire").role("segment").label("Fire once").checked(st.catch_up == CatchUp::FireOnceOnWake)
                    .focusable(true).px(10.0).py(5.0).center().radius(radius::SM)
                    .fill(if st.catch_up == CatchUp::FireOnceOnWake { tok::accent(0, true) } else { t.control_track })
                    .on_press(|s: &mut TaskHub| {
                        s.store.settings.catch_up = CatchUp::FireOnceOnWake;
                        s.mark_dirty();
                    })
                    .child(text("Fire once").font(type_::LABEL).color(t.knob)))
                .child(el().key("catch-skip").role("segment").label("Skip missed rituals").checked(st.catch_up == CatchUp::SkipMissedRituals)
                    .focusable(true).px(10.0).py(5.0).center().radius(radius::SM)
                    .fill(if st.catch_up == CatchUp::SkipMissedRituals { tok::accent(0, true) } else { t.control_track })
                    .on_press(|s: &mut TaskHub| {
                        s.store.settings.catch_up = CatchUp::SkipMissedRituals;
                        s.mark_dirty();
                    })
                    .child(text("Skip missed rituals").font(type_::LABEL)
                        .color(if st.catch_up == CatchUp::SkipMissedRituals { t.knob } else { t.text_secondary})))))
        .child(stepper_row("snooze", "Default snooze", st.default_snooze_mins, "min", t,
            |s: &mut TaskHub| {
                let v = &mut s.store.settings.default_snooze_mins;
                *v = (*v).saturating_sub(1).max(1);
                s.mark_dirty();
            },
            |s: &mut TaskHub| {
                let v = &mut s.store.settings.default_snooze_mins;
                *v = (*v + 1).min(120);
                s.mark_dirty();
            }))
        .child(stepper_row("hardcap", "Blocking hard cap", st.hard_cap_min, "min", t,
            |s: &mut TaskHub| {
                let v = &mut s.store.settings.hard_cap_min;
                *v = (*v).saturating_sub(1).max(1);
                s.mark_dirty();
            },
            |s: &mut TaskHub| {
                let v = &mut s.store.settings.hard_cap_min;
                *v = (*v + 1).min(120);
                s.mark_dirty();
            }))
        .child(text("Changes save automatically. Quitting is in the tray menu (or Cmd/Ctrl+Q).")
            .font(type_::LABEL).color(t.text_secondary))
}

pub fn view(s: &TaskHub, _cx: &mut Cx<TaskHub>) -> El {
    let t = tok::theme(true);
    let now = now_unix();
    let off = local_offset();

    let header = row().w_full().justify_between().center_y()
        .child(col().gap(2.0)
            .child(text("TaskHub").font(type_::TITLE).color(t.text))
            .child(text(next_up_label(s, now, off)).key("next-up")
                .font(type_::LABEL).color(t.text_secondary)))
        .child(row().gap(6.0).center_y()
            .child(tab_btn("tab-rules", "Rules", s.tab == Tab::Rules, t, Tab::Rules))
            .child(tab_btn("tab-history", "History", s.tab == Tab::History, t, Tab::History))
            .child(tab_btn("tab-settings", "Settings", s.tab == Tab::Settings, t, Tab::Settings))
            .child(el().key("new-rule").role("button").label("New rule").focusable(true)
                .px(12.0).py(5.0).center().radius(radius::SM)
                .fill(tok::accent(0, true))
                .hover(t.hover)
                .on_press(|s: &mut TaskHub| {
                    s.tab = Tab::Rules;
                    s.draft = Some(Draft::new(Kind::Reminder));
                })
                .child(text("+ New").font(type_::LABEL).color(t.knob))));

    let body = match s.tab {
        Tab::Rules => rules_tab(s, t, now, off),
        Tab::History => history_tab(s, t, off),
        Tab::Settings => settings_tab(s, t),
    };

    col().w_full().h_full().padding(20.0).gap(14.0).fill(t.bg)
        .child(header)
        .child(el().w_full().h(1.0).fill(t.separator))
        .child(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use rune::{Env, Runtime};
    use std::path::PathBuf;

    fn tap(rt: &mut Runtime<TaskHub>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("key {key} not found"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn new_ritual_rule_via_editor_buttons() {
        let mut store = Store::default_with_presets(1_700_000_000);
        store.rules.clear();
        store.next_id = 1;
        let state = TaskHub::new(store, PathBuf::from("unused.json"));
        let env = Env { system_dark: true, scale: 2.0 };
        let mut rt = Runtime::new(state, view, (900.0, 780.0), env);
        rt.frame(0.0);
        tap(&mut rt, "new-rule");
        tap(&mut rt, "kind-ritual");
        tap(&mut rt, "style-4");
        tap(&mut rt, "save-rule");
        assert_eq!(rt.state.store.rules.len(), 1);
        let r = &rt.state.store.rules[0];
        assert_eq!(r.kind, Kind::Ritual);
        assert_eq!(r.style, AlertStyle::FullscreenBreak { break_secs: 20 });
        assert!(matches!(r.trigger, Trigger::Every { minutes: 20, .. }));
    }

    #[test]
    fn reenable_completed_after_rule_rebases() {
        let now = now_unix();
        let mut store = Store::default_with_presets(now);
        store.rules = vec![AlertRule {
            id: 5,
            title: "After task".into(),
            body: String::new(),
            kind: Kind::Task,
            trigger: Trigger::AfterSecs { secs: 600, created: now - 10_000 },
            style: AlertStyle::ModalClosable,
            actions: vec![ActionKind::Done],
            snooze_mins: 10,
            escalate_after_min: None,
            break_text: String::new(),
            enabled: false,
            done: true,
            created_at: now - 10_000,
            next_fire_at: None,
        }];
        store.next_id = 6;
        let state = TaskHub::new(store, PathBuf::from("unused.json"));
        let env = Env { system_dark: true, scale: 2.0 };
        let mut rt = Runtime::new(state, view, (760.0, 540.0), env);
        rt.frame(0.0);
        tap(&mut rt, "enable-5");
        let r = &rt.state.store.rules[0];
        assert!(r.enabled);
        assert!(!r.done, "re-enable clears done");
        let next = r.next_fire_at.expect("rebased next fire");
        assert!(next >= now + 600 && next <= now_unix() + 600, "next={next} now={now}");
    }
}

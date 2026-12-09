//! Main window on rune-kit + the OpenCode theme: sidebar (wordmark, nav,
//! next-up card) + content column (Rules / History / Settings). All controls
//! and surfaces are kit components; layout is hand-built from kit tokens.

use crate::alert::tick;
use crate::model::*;
use crate::state::{Tab, TaskHub};
use crate::store::CatchUp;
use crate::ui_editor::{Draft, WEEKDAYS, editor_view};
use rune::{Color, Curve, Cx, Easing, El, ScrollSpec, TextStyle, Transition, col, el, row, text};
use rune_kit::{Badge, BadgeVariant, Button, ButtonVariant, ControlSize, Kit, SegmentedControl, Switch};

pub(crate) fn kit_of(cx: &Cx<TaskHub>) -> &'static Kit {
    rune_theme_opencode::kit(cx.system_dark())
}

pub(crate) fn switch_el<F: Fn(&mut TaskHub) + 'static>(key: &str, on: bool, k: &Kit, f: F) -> El {
    Switch::new(on).on_toggle(f).build(k).key(key.to_string())
}

/// Grouped card section (settings-demo recipe, kit tokens).
pub(crate) fn section(key: &str, title: &str, rows: Vec<El>, k: &Kit) -> El {
    let count = rows.len();
    let mut card = col()
        .key("card")
        .w_full()
        .padding(4.0)
        .fill(k.c.layer_01)
        .radius(k.radius.lg)
        .border(1.0, k.c.border_weak);
    for (i, r) in rows.into_iter().enumerate() {
        card = card.child(r);
        if i + 1 < count {
            card = card.child(el().key(format!("sep{i}")).h(1.0).ml(12.0).mr(12.0)
                .fill(k.c.border_weak).a11y_hidden());
        }
    }
    col()
        .key(key.to_string())
        .w_full()
        .gap(8.0)
        .child(text(title.to_string()).key("header").font(k.ty.small_medium).color(k.c.text_muted).ml(12.0))
        .child(card)
}

pub(crate) fn setting_row(key: &str, label: &str, desc: Option<&str>, control: El, k: &Kit) -> El {
    let mut left = col().gap(1.0).grow(1.0)
        .child(text(label.to_string()).font(k.ty.ui).color(k.c.text_base));
    if let Some(d) = desc {
        left = left.child(text(d.to_string()).font(k.ty.caption()).color(k.c.text_muted));
    }
    row().key(key.to_string())
        .h(44.0)
        .px(12.0)
        .center_y()
        .justify_between()
        .child(left)
        .child(control)
}

fn kind_role(kind: Kind, k: &Kit) -> rune_kit::StateColors {
    match kind {
        Kind::Reminder => k.c.info,
        Kind::Task => k.c.success,
        Kind::Ritual => k.c.warning,
    }
}

fn kind_glyph(kind: Kind) -> &'static str {
    match kind {
        Kind::Reminder => "R",
        Kind::Task => "✓",
        Kind::Ritual => "20",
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
            } else {
                let day_diff = (local_day_start(n, off) - local_day_start(now, off)) / 86_400;
                let when = if day_diff == 0 {
                    fmt_hm(n, off)
                } else if day_diff == 1 {
                    format!("Tomorrow {}", fmt_hm(n, off))
                } else {
                    let wd = ((n.div_euclid(86_400) + 3).rem_euclid(7)) as usize;
                    format!("{} {}", WEEKDAYS[wd % 7], fmt_hm(n, off))
                };
                format!("Next up {when} · {title}")
            }
        }
        None => "Nothing scheduled".into(),
    }
}

fn next_up_card_data(s: &TaskHub, now: i64) -> (String, String, f32) {
    if s.paused {
        return ("Paused".into(), "Alerts held".into(), 0.0);
    }
    let mut best: Option<&AlertRule> = None;
    for r in &s.store.rules {
        if r.enabled {
            if let Some(n) = r.next_fire_at {
                if best.is_none_or(|b| b.next_fire_at.is_some_and(|bn| n < bn)) {
                    best = Some(r);
                }
            }
        }
    }
    match best {
        Some(r) => {
            let n = r.next_fire_at.unwrap_or(now);
            let span = match r.trigger {
                Trigger::Every { minutes, .. } => i64::from(minutes.max(1)) * 60,
                Trigger::DailyAt { .. } => 86_400,
                Trigger::WeeklyAt { .. } => 7 * 86_400,
                _ => 3600,
            };
            let frac = if n <= now {
                1.0
            } else {
                (1.0 - (n - now) as f32 / span as f32).clamp(0.0, 1.0)
            };
            (fmt_hm(n, local_offset()), r.title.clone(), frac)
        }
        None => ("—".into(), "Nothing scheduled".into(), 0.0),
    }
}

fn nav_row(key: &str, label: &str, glyph: &str, selected: bool, badge: Option<String>, k: &Kit, tab: Tab) -> El {
    let mut r = row().key(key.to_string())
        .h(34.0)
        .px(8.0)
        .gap(10.0)
        .center_y()
        .radius(k.radius.md)
        .fill(if selected { k.c.layer_02 } else { Color::TRANSPARENT })
        .hover(k.c.hover)
        .press_scale(0.98)
        .focusable(true)
        .role("tab")
        .label(label.to_string())
        .checked(selected)
        .on_press(move |s: &mut TaskHub| s.tab = tab)
        .child(el().size(20.0, 20.0).radius(k.radius.sm)
            .fill(if selected { k.c.bg_accent } else { k.c.layer_02 })
            .center()
            .child(text(glyph.to_string()).font(k.ty.small_medium)
                .color(if selected { k.c.text_contrast } else { k.c.text_muted })))
        .child(text(label.to_string()).font(k.ty.ui)
            .color(if selected { k.c.text_base } else { k.c.text_muted }));
    if let Some(b) = badge {
        r = r.child(el().grow(1.0))
            .child(Badge::new(b).variant(BadgeVariant::Subtle).build(k));
    }
    r
}

fn sidebar(s: &TaskHub, k: &Kit, now: i64) -> El {
    let enabled = s.store.rules.iter().filter(|r| r.enabled).count();
    let (time_label, title_label, frac) = next_up_card_data(s, now);
    let hist_badge = if s.store.history.is_empty() {
        None
    } else {
        Some(s.store.history.len().to_string())
    };

    col().key("sidebar").w(216.0).h_full().padding(12.0).gap(6.0).fill(k.c.bg_deep)
        .child(row().key("logo").gap(10.0).center_y().px(4.0).py(6.0)
            .child(el().size(28.0, 28.0).radius(k.radius.md).fill(k.c.bg_accent).center()
                .child(text("T").font(TextStyle::new(14.0, 700.0)).color(k.c.text_contrast)))
            .child(col().gap(0.0)
                .child(text("TaskHub").font(k.ty.ui_medium).color(k.c.text_base))
                .child(text("reminders · rituals").font(k.ty.caption()).color(k.c.text_muted))))
        .child(el().h(10.0))
        .child(nav_row("tab-rules", "Rules", "R", s.tab == Tab::Rules, None, k, Tab::Rules))
        .child(nav_row("tab-history", "History", "H", s.tab == Tab::History, hist_badge, k, Tab::History))
        .child(nav_row("tab-settings", "Settings", "S", s.tab == Tab::Settings, None, k, Tab::Settings))
        .child(el().grow(1.0))
        .child(col().key("next-card").w_full().gap(6.0).padding(12.0)
            .radius(k.radius.lg)
            .fill(k.c.layer_01)
            .border(1.0, k.c.border_weak)
            .child(text(if s.paused { "PAUSED" } else { "NEXT UP" })
                .font(k.ty.text_xsmall_medium)
                .color(if s.paused { k.c.warning.fg } else { k.c.text_muted }))
            .child(text(time_label).font(TextStyle::new(22.0, 600.0)).color(k.c.text_base))
            .child(text(title_label).font(k.ty.small).color(k.c.text_muted).truncate())
            .child(el().key("next-progress").w_full().h(4.0).radius(2.0).fill(k.c.layer_02)
                .child(el().w(168.0 * frac).h(4.0).radius(2.0).fill(k.c.bg_accent)))
            .child(text(format!("{enabled} active · {} rules", s.store.rules.len()))
                .font(k.ty.caption()).color(k.c.text_faint)))
}

fn rule_row(r: &AlertRule, selected: bool, k: &Kit, now: i64, off: time::UtcOffset) -> El {
    let id = r.id;
    let role = kind_role(r.kind, k);
    let toggle = switch_el(&format!("enable-{id}"), r.enabled, k, move |s: &mut TaskHub| {
        let now = now_unix();
        let off = local_offset();
        if let Some(rule) = s.rule_mut(id) {
            rule.enabled = !rule.enabled;
            if rule.enabled {
                rule.done = false;
                match rule.trigger {
                    Trigger::At(t) if t <= now => rule.next_fire_at = Some(now),
                    Trigger::AfterSecs { secs, .. } => {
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

    row().key(format!("rule-{id}"))
        .w_full()
        .h(46.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(k.radius.lg)
        .fill(if selected { k.c.layer_02 } else { k.c.layer_01 })
        .border(1.0, if selected { k.c.border_focus } else { k.c.border_weak })
        .hover(k.c.hover)
        .press_scale(0.98)
        .focusable(true)
        .transition(Transition::opacity())
        .transition_motion(Curve::tween(0.18, Easing::EASE_OUT), Curve::tween(0.18, Easing::EASE_OUT))
        .on_press(move |s: &mut TaskHub| {
            if let Some(r) = s.rule(id).cloned() {
                let off = local_offset();
                s.draft = Some(Draft::from_rule(&r, off));
            }
        })
        .child(el().w(3.0).h(22.0).radius(2.0)
            .fill(if selected { k.c.bg_accent } else { Color::TRANSPARENT }))
        .child(el().size(28.0, 28.0).radius(k.radius.md).fill(role.bg).center()
            .child(text(kind_glyph(r.kind)).font(k.ty.small_medium).color(role.fg)))
        .child(col().gap(1.0).grow(1.0).min_w(0.0)
            .child(text(r.title.clone()).font(k.ty.ui)
                .color(if r.done || !r.enabled { k.c.text_muted } else { k.c.text_base })
                .truncate())
            .child(text(trigger_summary(r, now, off)).font(k.ty.caption()).color(k.c.text_muted).truncate()))
        .child(Badge::new(style_label(r.style)).variant(BadgeVariant::Subtle).build(k))
        .child(toggle)
}

fn group_label(label: &str, k: &Kit) -> El {
    row().key(format!("group-{label}")).px(6.0).py(2.0)
        .child(text(label.to_string()).font(k.ty.small_medium).color(k.c.text_muted))
}

fn rules_tab(s: &TaskHub, k: &Kit, now: i64, off: time::UtcOffset) -> El {
    let editing_id = s.draft.as_ref().and_then(|d| d.editing);
    let mut list = col().key("list").w(288.0).gap(6.0);
    if s.store.rules.is_empty() {
        list = list.child(el().w_full().padding(20.0).radius(k.radius.lg).fill(k.c.layer_01)
            .border(1.0, k.c.border_weak).center()
            .child(col().gap(8.0).center()
                .child(text("No rules yet").font(k.ty.ui).color(k.c.text_base))
                .child(text("Create your first reminder, task, or ritual.")
                    .font(k.ty.caption()).color(k.c.text_muted))));
    }
    for (label, want_enabled) in [("ACTIVE", true), ("PAUSED", false)] {
        let group: Vec<&AlertRule> = s.store.rules.iter().filter(|r| r.enabled == want_enabled).collect();
        if group.is_empty() {
            continue;
        }
        list = list.child(group_label(label, k));
        for r in group {
            list = list.child(rule_row(r, editing_id == Some(r.id), k, now, off));
        }
    }
    let list_scrolled = list.scroll(ScrollSpec::default()).h_full().min_h(0.0);

    let right = match &s.draft {
        Some(_) => editor_view(s, k),
        None => el().grow(1.0).center()
            .child(col().gap(10.0).center()
                .child(el().size(48.0, 48.0).radius(24.0).fill(k.c.layer_02).center()
                    .child(text("T").font(TextStyle::new(20.0, 600.0)).color(k.c.text_muted)))
                .child(text("Nothing selected").font(TextStyle::new(15.0, 600.0)).color(k.c.text_base))
                .child(text("Pick a rule on the left, or create a new one.")
                    .font(k.ty.ui).color(k.c.text_muted))
                .child(Button::new("+ New rule")
                    .variant(ButtonVariant::Contrast)
                    .on_press(|s: &mut TaskHub| {
                        s.draft = Some(Draft::new(Kind::Reminder));
                    })
                    .build(k)
                    .key("new-rule-empty"))),
    };

    row().key("rules").w_full().grow(1.0).min_h(0.0).gap(12.0)
        .child(list_scrolled)
        .child(right)
}

fn outcome_badge(outcome: Outcome, k: &Kit) -> El {
    let (label, variant) = match outcome {
        Outcome::Done => ("Done", BadgeVariant::Success),
        Outcome::Dismissed => ("Dismissed", BadgeVariant::Subtle),
        Outcome::Ignored => ("Ignored", BadgeVariant::Subtle),
        Outcome::Skipped => ("Skipped", BadgeVariant::Danger),
        Outcome::Snoozed => ("Snoozed", BadgeVariant::Warning),
    };
    Badge::new(label).variant(variant).build(k)
}

fn history_tab(s: &TaskHub, k: &Kit, off: time::UtcOffset) -> El {
    let events: Vec<&crate::store::HistoryEvent> = s.store.history.iter().rev().take(120).collect();
    let rows: Vec<El> = if events.is_empty() {
        vec![row().key("hist-empty").h(36.0).px(12.0).center_y()
            .child(text("Nothing has fired yet.").font(k.ty.ui).color(k.c.text_muted))]
    } else {
        events.iter().enumerate().map(|(i, ev)| {
            row().key(format!("hist-{i}")).h(36.0).px(12.0).gap(12.0).center_y()
                .child(text(fmt_hm(ev.at, off)).w(44.0).font(k.ty.small).color(k.c.text_muted))
                .child(text(ev.title.clone()).font(k.ty.ui).color(k.c.text_base).grow(1.0).truncate())
                .child(outcome_badge(ev.outcome, k))
        }).collect()
    };
    col().key("history").w_full().grow(1.0).min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(section("history-group", "RECENT ACTIVITY", rows, k))
}

fn pick_catchup(s: &mut TaskHub, i: usize) {
    s.store.settings.catch_up = if i == 0 { CatchUp::FireOnceOnWake } else { CatchUp::SkipMissedRituals };
    s.mark_dirty();
}

fn stepper(key: &str, value: u32, k: &Kit, dec: fn(&mut TaskHub), inc: fn(&mut TaskHub)) -> El {
    let btn = |kk: &str, glyph: &str, f: fn(&mut TaskHub)| {
        el().key(kk.to_string()).role("button").label(glyph.to_string()).focusable(true)
            .size(26.0, 26.0).center().radius(k.radius.md).fill(k.c.layer_02)
            .border(1.0, k.c.border_weak)
            .hover(k.c.hover).press_scale(0.95).on_press(f)
            .child(text(glyph.to_string()).font(k.ty.ui_medium).color(k.c.text_base))
    };
    row().key(format!("{key}-ctrl")).gap(8.0).center_y()
        .child(btn(&format!("{key}-dec"), "-", dec))
        .child(text(format!("{value} min")).key(format!("{key}-value")).w(56.0).center().font(k.ty.ui).color(k.c.text_base))
        .child(btn(&format!("{key}-inc"), "+", inc))
}

fn settings_tab(s: &TaskHub, k: &Kit) -> El {
    let st = &s.store.settings;
    let catch_idx = if st.catch_up == CatchUp::FireOnceOnWake { 0 } else { 1 };
    col().key("settings").w_full().grow(1.0).min_h(0.0).gap(16.0).padding(2.0)
        .child(section("set-general", "GENERAL", vec![
            setting_row("set-login-row", "Launch at login", Some("Start in the tray when you sign in"),
                switch_el("set-login", st.launch_at_login, k, |s: &mut TaskHub| {
                    s.store.settings.launch_at_login = !s.store.settings.launch_at_login;
                    s.mark_dirty();
                    let want = s.store.settings.launch_at_login;
                    crate::apply_launch_at_login(s.app_handle.clone(), want);
                }), k),
            setting_row("pause-row", "Pause all alerts", Some("Alerts already on screen keep their timers"),
                switch_el("pause-all", s.paused, k, |s: &mut TaskHub| {
                    s.paused = !s.paused;
                    s.fx.tray_dirty = true;
                }), k),
        ], k))
        .child(section("set-missed", "MISSED ALERTS", vec![
            setting_row("catch-row", "Missed while asleep / paused", Some("Applied on wake or unpause"),
                SegmentedControl::new(&["Fire once", "Skip missed"], Some(catch_idx))
                    .on_pick(|s: &mut TaskHub, i, _tx| pick_catchup(s, i))
                    .build(k)
                    .key("catch"), k),
        ], k))
        .child(section("set-timings", "TIMINGS", vec![
            setting_row("snooze-row", "Default snooze", None,
                stepper("snooze", st.default_snooze_mins, k,
                    |s: &mut TaskHub| {
                        let v = &mut s.store.settings.default_snooze_mins;
                        *v = (*v).saturating_sub(1).max(1);
                        s.mark_dirty();
                    },
                    |s: &mut TaskHub| {
                        let v = &mut s.store.settings.default_snooze_mins;
                        *v = (*v + 1).min(120);
                        s.mark_dirty();
                    }), k),
            setting_row("hardcap-row", "Blocking hard cap", Some("Auto-snoozes a blocking alert after this long"),
                stepper("hardcap", st.hard_cap_min, k,
                    |s: &mut TaskHub| {
                        let v = &mut s.store.settings.hard_cap_min;
                        *v = (*v).saturating_sub(1).max(1);
                        s.mark_dirty();
                    },
                    |s: &mut TaskHub| {
                        let v = &mut s.store.settings.hard_cap_min;
                        *v = (*v + 1).min(120);
                        s.mark_dirty();
                    }), k),
        ], k))
        .scroll(ScrollSpec::default())
}

pub fn view(s: &TaskHub, cx: &mut Cx<TaskHub>) -> El {
    let k = kit_of(cx);
    let now = now_unix();
    let off = local_offset();

    let (pane_title, subtitle) = match s.tab {
        Tab::Rules => {
            let enabled = s.store.rules.iter().filter(|r| r.enabled).count();
            ("Rules".to_string(),
             format!("{} rules · {enabled} active · {}", s.store.rules.len(), next_up_label(s, now, off)))
        }
        Tab::History => ("History".to_string(), "Everything that fired, newest first".to_string()),
        Tab::Settings => ("Settings".to_string(), "Preferences and this app's behaviour".to_string()),
    };

    let header = row().w_full().h(44.0).justify_between().center_y()
        .child(col().gap(1.0)
            .child(text(pane_title).font(TextStyle::new(17.0, 600.0)).color(k.c.text_base))
            .child(text(subtitle).font(k.ty.caption()).color(k.c.text_muted)))
        .child(Button::new("+ New rule")
            .variant(ButtonVariant::Contrast)
            .control_size(ControlSize::Large)
            .on_press(|s: &mut TaskHub| {
                s.tab = Tab::Rules;
                s.draft = Some(Draft::new(Kind::Reminder));
            })
            .build(k)
            .key("new-rule"));

    let body = match s.tab {
        Tab::Rules => rules_tab(s, k, now, off),
        Tab::History => history_tab(s, k, off),
        Tab::Settings => settings_tab(s, k),
    };

    let frame = row().w_full().h_full().fill(k.c.bg_base)
        .child(sidebar(s, k, now))
        .child(el().w(1.0).h_full().fill(k.c.border_weak))
        .child(col().grow(1.0).min_w(0.0).h_full().padding(16.0).gap(12.0)
            .child(header)
            .child(el().w_full().h(1.0).fill(k.c.border_weak))
            .child(body));

    rune_kit::root(frame, [])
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
        let mut rt = Runtime::new(state, view, (1000.0, 860.0), env);
        rt.frame(0.0);
        tap(&mut rt, "new-rule");
        // Kit SegmentedControl segments are keyed positionally (segment0..N)
        // scoped per control, so drive kind/style via draft state and tap the
        // real Save button; assert the controls themselves render.
        assert!(rt.find("kinds").is_some());
        assert!(rt.find("styles").is_some());
        assert!(rt.find("save-rule").is_some());
        {
            let d = rt.state.draft.as_mut().expect("draft after +New");
            d.kind = Kind::Ritual;
            d.mode = crate::ui_editor::TriggerMode::Every;
            d.style_idx = 4;
            d.amount = rune::TextEdit::new("20");
        }
        rt.frame(1.0 / 60.0);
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
        let mut rt = Runtime::new(state, view, (880.0, 600.0), env);
        rt.frame(0.0);
        tap(&mut rt, "enable-5");
        let r = &rt.state.store.rules[0];
        assert!(r.enabled);
        assert!(!r.done, "re-enable clears done");
        let next = r.next_fire_at.expect("rebased next fire");
        assert!(next >= now + 600 && next <= now_unix() + 600, "next={next} now={now}");
    }
}

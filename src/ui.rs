//! Main window on rune-kit + the OpenCode theme: sidebar (wordmark, nav,
//! next-up card) + content column (Rules / History / Settings). Flat
//! headings-and-dividers layout; every control is a kit component.

use crate::alert::tick;
use crate::model::*;
use crate::state::{Tab, Kairos};
use crate::store::CatchUp;
use crate::ui_editor::{Draft, WEEKDAYS, editor_view};
use rune::{Color, Curve, Cx, Easing, El, Icon, ScrollSpec, TextStyle, Transition, col, el, row, text};
use rune_kit::{Badge, BadgeVariant, Button, ButtonVariant, ControlSize, Kit, SegmentedControl, Switch};
use std::sync::OnceLock;

pub(crate) fn kit_of(cx: &Cx<Kairos>) -> &'static Kit {
    themed_kit(cx.system_dark())
}

/// Theme kit with two token adjustments: the segmented selected pill
/// (filled with `bg_base`) gets the raised surface instead of the page
/// black, and radii collapse to controls 6 / cards 10.
fn themed_kit(dark: bool) -> &'static Kit {
    static DARK: OnceLock<&'static Kit> = OnceLock::new();
    static LIGHT: OnceLock<&'static Kit> = OnceLock::new();
    let cell = if dark { &DARK } else { &LIGHT };
    cell.get_or_init(|| {
        let mut k = (*rune_theme_opencode::kit(dark)).clone();
        k.c.bg_base = k.c.layer_03;
        k.radius.md = 6.0;
        k.radius.lg = 10.0;
        Box::leak(Box::new(k))
    })
}

// Lucide-style stroke icons (24 viewBox), rendered via rune::icon.
pub(crate) const BELL: Icon = Icon { name: "bell", view: 24.0, body: r#"<path d="M6 8a6 6 0 0 1 12 0c0 7 3 8 3 8H3s3-1 3-8" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M10.3 20a1.9 1.9 0 0 0 3.4 0" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"# };
pub(crate) const LIST: Icon = Icon { name: "list", view: 24.0, body: r#"<path d="M9 6h11M9 12h11M9 18h11" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/><path d="M4 6h.01M4 12h.01M4 18h.01" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round"/>"# };
pub(crate) const HISTORY: Icon = Icon { name: "history", view: 24.0, body: r#"<path d="M3 12a9 9 0 1 0 9-9 9.7 9.7 0 0 0-6.7 2.7L3 8" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M3 3v5h5M12 7v5l4 2" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"# };
pub(crate) const SLIDERS: Icon = Icon { name: "sliders", view: 24.0, body: r#"<path d="M5 21v-6M5 10V3M12 21v-7M12 9V3M19 21v-4M19 12V3" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/><path d="M2.5 15h5M9.5 9h5M16.5 12h5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"# };
pub(crate) const REPEAT: Icon = Icon { name: "repeat", view: 24.0, body: r#"<path d="m17 2 4 4-4 4" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M3 11v-1a4 4 0 0 1 4-4h14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="m7 22-4-4 4-4" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M21 13v1a4 4 0 0 1-4 4H3" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"# };
pub(crate) const CHECK_SQ: Icon = Icon { name: "check-square", view: 24.0, body: r#"<rect x="3" y="3" width="18" height="18" rx="3" fill="none" stroke="currentColor" stroke-width="2"/><path d="m8.5 12.5 2.5 2.5 4.5-5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"# };

pub(crate) const RING_GAP: Icon = Icon { name: "kairos-ring", view: 24.0, body: r#"<path d="M16.3 4.6 A8.5 8.5 0 1 0 20.4 10.5" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"/>"# };

pub(crate) fn icon_el(icon: &'static Icon, size: f32, color: Color) -> El {
    rune::icon(icon, size).color(color)
}

pub(crate) fn switch_el<F: Fn(&mut Kairos) + 'static>(key: &str, on: bool, k: &Kit, f: F) -> El {
    Switch::new(on).flat().on_toggle(f).build(k).key(key.to_string())
}

/// Switch without its own handler — the enclosing row handles the press.
pub(crate) fn visual_switch(key: &str, on: bool, k: &Kit) -> El {
    Switch::new(on).flat().build(k).key(key.to_string())
}

/// Heading + hairline-divided rows (no card). `toggle`: whole-row click.
pub(crate) fn section(key: &str, title: &str, rows: Vec<El>, k: &Kit) -> El {
    let count = rows.len();
    let mut body = col().key("section-body").w_full();
    for (i, r) in rows.into_iter().enumerate() {
        body = body.child(r);
        if i + 1 < count {
            body = body.child(el().key(format!("sep{i}")).h(1.0).ml(12.0).mr(12.0)
                .fill(k.c.border_weak).a11y_hidden());
        }
    }
    col()
        .key(key.to_string())
        .w_full()
        .gap(8.0)
        .child(text(title.to_string()).key("header")
            .font(TextStyle::new(13.0, 600.0)).color(k.c.text_base).ml(12.0))
        .child(body)
}

pub(crate) fn setting_row(
    key: &str,
    label: &str,
    desc: Option<&str>,
    control: El,
    k: &Kit,
    toggle: Option<fn(&mut Kairos)>,
) -> El {
    let mut left = col().gap(1.0).grow(1.0).min_w(0.0)
        .child(text(label.to_string()).font(TextStyle::new(13.0, 500.0)).color(k.c.text_muted));
    if let Some(d) = desc {
        left = left.child(text(d.to_string()).font(k.ty.caption()).color(k.c.text_muted));
    }
    let mut r = row().key(key.to_string())
        .h(44.0)
        .px(12.0)
        .center_y()
        .justify_between()
        .child(left)
        .child(control);
    if let Some(t) = toggle {
        r = r.hover(k.c.hover)
            .focusable(true)
            .press_scale(0.99)
            .on_press(move |s: &mut Kairos| t(s));
    }
    r
}

fn kind_icon(kind: Kind) -> &'static Icon {
    match kind {
        Kind::Reminder => &BELL,
        Kind::Task => &CHECK_SQ,
        Kind::Ritual => &REPEAT,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LayoutMode {
    Wide,
    Medium,
    Narrow,
}

fn layout_mode(width: f32) -> LayoutMode {
    if width >= 1120.0 {
        LayoutMode::Wide
    } else if width >= 720.0 {
        LayoutMode::Medium
    } else {
        LayoutMode::Narrow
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
        AlertStyle::OsNotification => "OS notification",
        AlertStyle::ToastPopup { .. } => "Popup",
        AlertStyle::ModalClosable => "Modal",
        AlertStyle::ModalBlocking => "Blocking",
        AlertStyle::FullscreenBreak { .. } => "Full-screen break",
    }
}

pub fn next_up_label(s: &Kairos, now: i64, off: time::UtcOffset) -> String {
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

fn next_up_card_data(s: &Kairos, now: i64) -> (String, String, f32) {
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

fn nav_row(key: &str, label: &str, icon: &'static Icon, selected: bool, badge: Option<String>, k: &Kit, tab: Tab) -> El {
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
        .on_press(move |s: &mut Kairos| s.tab = tab)
        .child(icon_el(icon, 16.0, if selected { k.c.text_base } else { k.c.text_muted }))
        .child(text(label.to_string()).font(k.ty.ui)
            .color(if selected { k.c.text_base } else { k.c.text_muted }));
    if let Some(b) = badge {
        r = r.child(el().grow(1.0))
            .child(Badge::new(b).variant(BadgeVariant::Subtle).build(k));
    }
    r
}

fn sidebar_full(s: &Kairos, k: &Kit, now: i64) -> El {
    let enabled = s.store.rules.iter().filter(|r| r.enabled).count();
    let (time_label, title_label, frac) = next_up_card_data(s, now);
    let hist_badge = if s.store.history.is_empty() {
        None
    } else {
        Some(s.store.history.len().to_string())
    };

    col().key("sidebar").w(216.0).h_full().padding(12.0).gap(4.0).fill(k.c.bg_deep)
        .child(row().key("logo").gap(10.0).center_y().px(4.0).py(6.0)
            .child(el().size(28.0, 28.0).radius(k.radius.md).fill(k.c.bg_accent).center()
                .child(icon_el(&RING_GAP, 17.0, k.c.text_contrast)))
            .child(col().gap(0.0)
                .child(text("Kairos").font(k.ty.ui_medium).color(k.c.text_base))
                .child(text("on time, on cue").font(k.ty.caption()).color(k.c.text_muted))))
        .child(el().h(12.0))
        .child(nav_row("tab-rules", "Rules", &LIST, s.tab == Tab::Rules, None, k, Tab::Rules))
        .child(nav_row("tab-history", "History", &HISTORY, s.tab == Tab::History, hist_badge, k, Tab::History))
        .child(nav_row("tab-settings", "Settings", &SLIDERS, s.tab == Tab::Settings, None, k, Tab::Settings))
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
                .font(k.ty.caption()).color(k.c.text_muted)))
}


fn rail(s: &Kairos, k: &Kit) -> El {
    let nav_btn = |key: &str, icon: &'static Icon, selected: bool, tab: Tab, k: &Kit| {
        el().key(key.to_string())
            .size(36.0, 36.0)
            .radius(k.radius.md)
            .fill(if selected { k.c.layer_02 } else { Color::TRANSPARENT })
            .hover(k.c.hover)
            .press_scale(0.95)
            .focusable(true)
            .role("tab")
            .checked(selected)
            .center()
            .on_press(move |s: &mut Kairos| s.tab = tab)
            .child(icon_el(icon, 18.0, if selected { k.c.text_base } else { k.c.text_muted }))
    };
    col().key("rail").w(60.0).h_full().padding(8.0).gap(6.0).fill(k.c.bg_deep)
        .child(el().size(32.0, 32.0).radius(k.radius.md).fill(k.c.bg_accent).center()
            .child(icon_el(&RING_GAP, 18.0, k.c.text_contrast)))
        .child(el().h(12.0))
        .child(nav_btn("tab-rules", &LIST, s.tab == Tab::Rules, Tab::Rules, k))
        .child(nav_btn("tab-history", &HISTORY, s.tab == Tab::History, Tab::History, k))
        .child(nav_btn("tab-settings", &SLIDERS, s.tab == Tab::Settings, Tab::Settings, k))
        .child(el().grow(1.0))
        .child(el().size(36.0, 36.0).center()
            .child(icon_el(&BELL, 16.0, k.c.text_faint)))
}

fn topbar(s: &Kairos, k: &Kit, now: i64, width: f32) -> El {
    let (next_time, next_title, _) = next_up_card_data(s, now);
    let pill = |key: &str, label: &str, icon: &'static Icon, selected: bool, tab: Tab, k: &Kit| {
        let mut r = row().key(key.to_string())
            .h(32.0)
            .px(10.0)
            .gap(6.0)
            .center_y()
            .radius(k.radius.md)
            .fill(if selected { k.c.layer_02 } else { Color::TRANSPARENT })
            .hover(k.c.hover)
            .press_scale(0.98)
            .focusable(true)
            .role("tab")
            .label(label.to_string())
            .checked(selected)
            .on_press(move |s: &mut Kairos| s.tab = tab)
            .child(icon_el(icon, 15.0, if selected { k.c.text_base } else { k.c.text_muted }));
        if width >= 520.0 {
            r = r.child(text(label.to_string()).font(k.ty.ui)
                .color(if selected { k.c.text_base } else { k.c.text_muted }));
        }
        r
    };
    let mut bar = row().key("topbar").w_full().h(52.0).px(12.0).gap(8.0).center_y()
        .fill(k.c.bg_deep)
        .child(el().size(28.0, 28.0).radius(k.radius.md).fill(k.c.bg_accent).center()
            .child(icon_el(&RING_GAP, 16.0, k.c.text_contrast)))
        .child(text("Kairos").font(k.ty.ui_medium).color(k.c.text_base))
        .child(el().w(8.0))
        .child(pill("tab-rules", "Rules", &LIST, s.tab == Tab::Rules, Tab::Rules, k))
        .child(pill("tab-history", "History", &HISTORY, s.tab == Tab::History, Tab::History, k))
        .child(pill("tab-settings", "Settings", &SLIDERS, s.tab == Tab::Settings, Tab::Settings, k))
        .child(el().grow(1.0));
    if width >= 640.0 {
        bar = bar.child(text(format!("{next_time} · {next_title}"))
            .font(k.ty.caption()).color(k.c.text_muted).truncate().w(180.0));
    }
    bar.child(Button::new("+ New")
        .variant(ButtonVariant::Submit)
        .on_press(|s: &mut Kairos| {
            s.tab = Tab::Rules;
            s.draft = Some(Draft::new(Kind::Reminder));
        })
        .build(k)
        .key("new-rule"))
}

fn rule_row(r: &AlertRule, selected: bool, k: &Kit, now: i64, off: time::UtcOffset) -> El {
    let id = r.id;
    let toggle = switch_el(&format!("enable-{id}"), r.enabled, k, move |s: &mut Kairos| {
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

    let summary = format!("{} · {}", trigger_summary(r, now, off), style_label(r.style));
    let row_el = row().key(format!("rule-{id}"))
        .w_full()
        .h(46.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(k.radius.lg)
        .fill(if selected { k.c.layer_02 } else { Color::TRANSPARENT })
        .hover(k.c.hover)
        .press_scale(0.99)
        .focusable(true)
        .transition(Transition::opacity())
        .transition_motion(Curve::tween(0.18, Easing::EASE_OUT), Curve::tween(0.18, Easing::EASE_OUT))
        .on_press(move |s: &mut Kairos| {
            if let Some(r) = s.rule(id).cloned() {
                let off = local_offset();
                s.draft = Some(Draft::from_rule(&r, off));
            }
        })
        .child(el().size(28.0, 28.0).radius(k.radius.md).fill(k.c.layer_02).center()
            .child(icon_el(kind_icon(r.kind), 16.0,
                if selected { k.c.text_base } else { k.c.text_muted })))
        .child(col().gap(1.0).grow(1.0).min_w(0.0)
            .child(text(r.title.clone()).font(k.ty.body_medium)
                .color(if r.done || !r.enabled { k.c.text_muted } else { k.c.text_base })
                .truncate())
            .child(text(summary).font(k.ty.text_xsmall).color(k.c.text_muted).truncate()))
        .child(toggle);
    if r.enabled {
        row_el
    } else {
        row_el.opacity(0.55)
    }
}

fn group_label(label: &str, k: &Kit) -> El {
    row().key(format!("group-{label}")).px(6.0).py(2.0)
        .child(text(label.to_string()).font(k.ty.small_medium).color(k.c.text_muted))
}

fn rules_tab(s: &Kairos, k: &Kit, now: i64, off: time::UtcOffset, mode: LayoutMode) -> El {
    let editing_id = s.draft.as_ref().and_then(|d| d.editing);
    let build_list = |width: Option<f32>| -> El {
        let mut list = col().key("list").gap(6.0);
        list = match width {
            Some(w) => list.w(w),
            None => list.w_full(),
        };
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
        list
    };

    let right = match &s.draft {
        Some(_) => editor_view(s, k),
        None => el().grow(1.0).center()
            .child(col().gap(10.0).center()
                .child(el().size(48.0, 48.0).radius(24.0).fill(k.c.layer_02).center()
                    .child(icon_el(&RING_GAP, 22.0, k.c.text_muted)))
                .child(text("Nothing selected").font(TextStyle::new(15.0, 600.0)).color(k.c.text_base))
                .child(text("Pick a rule above, or create a new one.")
                    .font(k.ty.ui).color(k.c.text_muted))
                .child(Button::new("+ New rule")
                    .variant(ButtonVariant::Submit)
                    .on_press(|s: &mut Kairos| {
                        s.draft = Some(Draft::new(Kind::Reminder));
                    })
                    .build(k)
                    .key("new-rule-empty"))),
    };

    match mode {
        LayoutMode::Narrow => col().key("rules").w_full().grow(1.0).min_h(0.0).gap(12.0)
            .child(build_list(None).scroll(ScrollSpec::default()).h(176.0))
            .child(right),
        LayoutMode::Medium => row().key("rules").w_full().grow(1.0).min_h(0.0).gap(12.0)
            .child(build_list(Some(264.0)).scroll(ScrollSpec::default()).h_full().min_h(0.0))
            .child(right),
        LayoutMode::Wide => row().key("rules").w_full().grow(1.0).min_h(0.0).gap(12.0)
            .child(build_list(Some(292.0)).scroll(ScrollSpec::default()).h_full().min_h(0.0))
            .child(right),
    }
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

fn history_tab(s: &Kairos, k: &Kit, off: time::UtcOffset) -> El {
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
        .child(section("history-group", "Recent activity", rows, k))
}

fn pick_catchup(s: &mut Kairos, i: usize) {
    s.store.settings.catch_up = if i == 0 { CatchUp::FireOnceOnWake } else { CatchUp::SkipMissedRituals };
    s.mark_dirty();
}

fn toggle_launch(s: &mut Kairos) {
    s.store.settings.launch_at_login = !s.store.settings.launch_at_login;
    s.mark_dirty();
    let want = s.store.settings.launch_at_login;
    crate::apply_launch_at_login(s.app_handle.clone(), want);
}

fn toggle_pause(s: &mut Kairos) {
    s.paused = !s.paused;
    s.fx.tray_dirty = true;
}

fn stepper(key: &str, value: u32, k: &Kit, dec: fn(&mut Kairos), inc: fn(&mut Kairos)) -> El {
    let btn = |kk: &str, glyph: &str, f: fn(&mut Kairos)| {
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

fn settings_tab(s: &Kairos, k: &Kit) -> El {
    let st = &s.store.settings;
    let catch_idx = if st.catch_up == CatchUp::FireOnceOnWake { 0 } else { 1 };
    col().key("settings").w_full().grow(1.0).min_h(0.0).gap(24.0).padding(2.0)
        .child(section("set-general", "General", vec![
            setting_row("set-login-row", "Launch at login", Some("Start in the tray when you sign in"),
                visual_switch("set-login", st.launch_at_login, k), k, Some(toggle_launch)),
            setting_row("pause-row", "Pause all alerts", Some("Alerts already on screen keep their timers"),
                visual_switch("pause-all", s.paused, k), k, Some(toggle_pause)),
        ], k))
        .child(section("set-missed", "Missed alerts", vec![
            setting_row("catch-row", "Missed while asleep / paused", Some("Applied on wake or unpause"),
                SegmentedControl::new(&["Fire once", "Skip missed"], Some(catch_idx))
                    .on_pick(|s: &mut Kairos, i, _tx| pick_catchup(s, i))
                    .build(k)
                    .key("catch"), k, None),
        ], k))
        .child(section("set-timings", "Timings", vec![
            setting_row("snooze-row", "Default snooze", None,
                stepper("snooze", st.default_snooze_mins, k,
                    |s: &mut Kairos| {
                        let v = &mut s.store.settings.default_snooze_mins;
                        *v = (*v).saturating_sub(1).max(1);
                        s.mark_dirty();
                    },
                    |s: &mut Kairos| {
                        let v = &mut s.store.settings.default_snooze_mins;
                        *v = (*v + 1).min(120);
                        s.mark_dirty();
                    }), k, None),
            setting_row("hardcap-row", "Blocking hard cap", Some("Auto-snoozes a blocking alert after this long"),
                stepper("hardcap", st.hard_cap_min, k,
                    |s: &mut Kairos| {
                        let v = &mut s.store.settings.hard_cap_min;
                        *v = (*v).saturating_sub(1).max(1);
                        s.mark_dirty();
                    },
                    |s: &mut Kairos| {
                        let v = &mut s.store.settings.hard_cap_min;
                        *v = (*v + 1).min(120);
                        s.mark_dirty();
                    }), k, None),
        ], k))
        .scroll(ScrollSpec::default())
}

pub fn view(s: &Kairos, cx: &mut Cx<Kairos>) -> El {
    let k = kit_of(cx);
    let now = now_unix();
    let off = local_offset();
    let (win_w, _win_h) = cx.window_size();
    let mode = layout_mode(win_w);

    let enabled = s.store.rules.iter().filter(|r| r.enabled).count();
    let saved_hint = s.last_saved.is_some_and(|t| now - t >= 0 && now - t < 4);
    let (pane_title, subtitle) = match s.tab {
        Tab::Rules => {
            let base = format!("{} rules · {enabled} active", s.store.rules.len());
            ("Rules".to_string(), if saved_hint { format!("Saved · {base}") } else { base })
        }
        Tab::History => ("History".to_string(), "Everything that fired, newest first".to_string()),
        Tab::Settings => ("Settings".to_string(), "Preferences and this app's behaviour".to_string()),
    };

    let mut header = row().w_full().h(44.0).justify_between().center_y()
        .child(col().gap(1.0)
            .child(text(pane_title).font(TextStyle::new(17.0, 600.0)).color(k.c.text_base))
            .child(text(subtitle).font(k.ty.caption()).color(k.c.text_muted)));
    if mode != LayoutMode::Narrow {
        header = header.child(Button::new("+ New rule")
            .variant(ButtonVariant::Submit)
            .control_size(ControlSize::Large)
            .on_press(|s: &mut Kairos| {
                s.tab = Tab::Rules;
                s.draft = Some(Draft::new(Kind::Reminder));
            })
            .build(k)
            .key("new-rule"));
    }

    let body = match s.tab {
        Tab::Rules => rules_tab(s, k, now, off, mode),
        Tab::History => history_tab(s, k, off),
        Tab::Settings => settings_tab(s, k),
    };

    let main_col = col().grow(1.0).min_w(0.0).h_full().padding(16.0).gap(12.0)
        .child(header)
        .child(el().w_full().h(1.0).fill(k.c.border_weak))
        .child(body);

    let frame = match mode {
        LayoutMode::Wide => row().w_full().h_full().fill(k.c.page)
            .child(sidebar_full(s, k, now))
            .child(el().w(1.0).h_full().fill(k.c.border_weak))
            .child(main_col),
        LayoutMode::Medium => row().w_full().h_full().fill(k.c.page)
            .child(rail(s, k))
            .child(el().w(1.0).h_full().fill(k.c.border_weak))
            .child(main_col),
        LayoutMode::Narrow => col().w_full().h_full().fill(k.c.page)
            .child(topbar(s, k, now, win_w))
            .child(el().w_full().h(1.0).fill(k.c.border_weak))
            .child(main_col),
    };

    rune_kit::root(frame, [])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use rune::{Env, Runtime};
    use std::path::PathBuf;

    fn tap(rt: &mut Runtime<Kairos>, key: &str) {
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
        let state = Kairos::new(store, PathBuf::from("unused.json"));
        let env = Env { system_dark: true, scale: 2.0 };
        let mut rt = Runtime::new(state, view, (1000.0, 860.0), env);
        rt.frame(0.0);
        tap(&mut rt, "new-rule");
        // Kit SegmentedControl segments are keyed positionally (segment0..N)
        // scoped per control, so drive kind/style via draft state and tap the
        // real Save button; assert the controls themselves render.
        assert!(rt.find("kinds").is_some());
        assert!(rt.find("surface-4").is_some());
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
    fn preview_shows_alert_without_touching_rules() {
        let mut store = Store::default_with_presets(1_700_000_000);
        store.rules.clear();
        store.next_id = 1;
        let state = Kairos::new(store, PathBuf::from("unused.json"));
        let env = Env { system_dark: true, scale: 2.0 };
        let mut rt = Runtime::new(state, view, (1000.0, 860.0), env);
        rt.frame(0.0);
        tap(&mut rt, "new-rule");
        tap(&mut rt, "preview-surface");
        let fg = rt.state.foreground.as_ref().expect("preview foreground");
        assert_eq!(fg.occ, 0);
        assert_eq!(fg.style, AlertStyle::ToastPopup { auto_hide_secs: 8 });
        // Resolving the preview (Done button in the alert window) is a no-op for rules.
        assert!(crate::alert::resolve_active(
            &mut rt.state, 0,
            crate::alert::ResolveAction::Outcome(Outcome::Done),
            now_unix(), local_offset()));
        assert!(rt.state.foreground.is_none());
        assert!(rt.state.store.rules.is_empty());
        assert!(rt.state.store.history.is_empty());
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
        let state = Kairos::new(store, PathBuf::from("unused.json"));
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

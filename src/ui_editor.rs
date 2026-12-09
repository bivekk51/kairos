//! Rule editor: a morphing form over `Draft`, plus save/delete translation
//! into a validated `AlertRule`. All parsing/validation happens here so the
//! model stays pure.

use crate::alert::tick;
use crate::model::*;
use crate::state::TaskHub;
use rune::tok::{self, Theme, motion, radius, type_};
use rune::{El, ScrollSpec, TextEdit, TextStyle, col, el, row, text, text_input};

pub const STYLE_LABELS: [&str; 5] = ["OS notif", "Popup", "Modal", "Blocking", "Break"];
pub const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerMode {
    At,
    After,
    Every,
    Daily,
    Weekly,
}

pub struct Draft {
    pub editing: Option<u64>,
    pub kind: Kind,
    pub style_idx: usize,
    pub mode: TriggerMode,
    pub title: TextEdit,
    pub body: TextEdit,
    pub time_hm: TextEdit,
    pub amount: TextEdit,
    pub weekday: u8,
    pub snooze: TextEdit,
    pub escalate: TextEdit,
    pub break_secs: TextEdit,
    pub break_text: TextEdit,
    pub act_done: bool,
    pub act_snooze: bool,
    pub act_dismiss: bool,
    pub error: Option<String>,
}

impl Draft {
    pub fn new(kind: Kind) -> Self {
        Draft {
            editing: None,
            kind,
            style_idx: if kind == Kind::Ritual { 4 } else { 1 },
            mode: if kind == Kind::Ritual { TriggerMode::Every } else { TriggerMode::At },
            title: TextEdit::new(""),
            body: TextEdit::new(""),
            time_hm: TextEdit::new("09:00"),
            amount: TextEdit::new(if kind == Kind::Ritual { "20" } else { "30" }),
            weekday: 0,
            snooze: TextEdit::new("10"),
            escalate: TextEdit::new(""),
            break_secs: TextEdit::new("20"),
            break_text: TextEdit::new("Look at something about 6 metres away."),
            act_done: true,
            act_snooze: true,
            act_dismiss: kind != Kind::Ritual,
            error: None,
        }
    }

    pub fn from_rule(r: &AlertRule, off: time::UtcOffset) -> Self {
        let (mode, time_hm, amount, weekday) = match r.trigger {
            Trigger::At(t) => (TriggerMode::At, fmt_hm(t, off), String::new(), 0),
            Trigger::AfterSecs { secs, .. } => (TriggerMode::After, String::new(), (secs / 60).to_string(), 0),
            Trigger::Every { minutes, .. } => (TriggerMode::Every, String::new(), minutes.to_string(), 0),
            Trigger::DailyAt { hour, minute } => (TriggerMode::Daily, format!("{hour:02}:{minute:02}"), String::new(), 0),
            Trigger::WeeklyAt { weekday, hour, minute } => {
                (TriggerMode::Weekly, format!("{hour:02}:{minute:02}"), String::new(), weekday % 7)
            }
        };
        let style_idx = match r.style {
            AlertStyle::OsNotification => 0,
            AlertStyle::ToastPopup { .. } => 1,
            AlertStyle::ModalClosable => 2,
            AlertStyle::ModalBlocking => 3,
            AlertStyle::FullscreenBreak { .. } => 4,
        };
        let break_secs = match r.style {
            AlertStyle::FullscreenBreak { break_secs } => break_secs.to_string(),
            _ => "20".into(),
        };
        Draft {
            editing: Some(r.id),
            kind: r.kind,
            style_idx,
            mode,
            title: TextEdit::new(r.title.clone()),
            body: TextEdit::new(r.body.clone()),
            time_hm: TextEdit::new(time_hm),
            amount: TextEdit::new(amount),
            weekday,
            snooze: TextEdit::new(r.snooze_mins.to_string()),
            escalate: TextEdit::new(r.escalate_after_min.map(|m| m.to_string()).unwrap_or_default()),
            break_secs: TextEdit::new(break_secs),
            break_text: TextEdit::new(r.break_text.clone()),
            act_done: r.actions.contains(&ActionKind::Done),
            act_snooze: r.actions.contains(&ActionKind::Snooze),
            act_dismiss: r.actions.contains(&ActionKind::Dismiss),
            error: None,
        }
    }

    pub fn style(&self) -> AlertStyle {
        match self.style_idx {
            0 => AlertStyle::OsNotification,
            1 => AlertStyle::ToastPopup { auto_hide_secs: 8 },
            2 => AlertStyle::ModalClosable,
            3 => AlertStyle::ModalBlocking,
            _ => AlertStyle::FullscreenBreak {
                break_secs: parse_u32(&self.break_secs.text, 1, 3600).unwrap_or(20),
            },
        }
    }
}

fn parse_u32(s: &str, lo: u32, hi: u32) -> Option<u32> {
    s.trim().parse::<u32>().ok().filter(|v| *v >= lo && *v <= hi)
}

fn parse_hm(s: &str) -> Option<(u8, u8)> {
    let (h, m) = s.trim().split_once(':')?;
    Some((h.trim().parse::<u8>().ok().filter(|v| *v < 24)?,
          m.trim().parse::<u8>().ok().filter(|v| *v < 60)?))
}

fn build_rule(s: &TaskHub, d: &Draft, now: i64, off: time::UtcOffset) -> Result<AlertRule, String> {
    let title = {
        let t = d.title.text.trim();
        if t.is_empty() {
            match d.kind {
                Kind::Reminder => "Untitled reminder",
                Kind::Task => "Untitled task",
                Kind::Ritual => "Untitled ritual",
            }.to_string()
        } else {
            t.to_string()
        }
    };
    let style = d.style();
    let (editing_id, created_at, enabled) = match d.editing {
        Some(id) => match s.rule(id) {
            Some(r) => (id, r.created_at, r.enabled),
            None => (s.store.next_id, now, true),
        },
        None => (s.store.next_id, now, true),
    };
    let mut rule = AlertRule {
        id: editing_id,
        title,
        body: d.body.text.trim().to_string(),
        kind: d.kind,
        trigger: Trigger::At(now),
        style,
        actions: Vec::new(),
        snooze_mins: parse_u32(&d.snooze.text, 1, 1440).unwrap_or(s.store.settings.default_snooze_mins),
        escalate_after_min: {
            let e = d.escalate.text.trim();
            if e.is_empty() {
                None
            } else {
                Some(parse_u32(e, 1, 10080).ok_or("Escalation minutes must be a number (or blank).")?)
            }
        },
        break_text: d.break_text.text.trim().to_string(),
        enabled,
        done: false,
        created_at,
        next_fire_at: None,
    };

    let fits = |kind: Kind, mode: TriggerMode| match kind {
        Kind::Ritual => mode == TriggerMode::Every,
        _ => mode != TriggerMode::Every,
    };
    if !fits(d.kind, d.mode) {
        return Err("That trigger does not fit this kind. Rituals repeat on an interval; reminders and tasks are one-time, daily, or weekly.".into());
    }

    rule.next_fire_at = Some(match d.mode {
        TriggerMode::At => {
            let (h, m) = parse_hm(&d.time_hm.text).ok_or("Time must look like 15:00.")?;
            let t = local_day_start(now, off) + i64::from(h) * 3600 + i64::from(m) * 60;
            rule.trigger = Trigger::At(t);
            t // past times stay past: tick fires them once, immediately
        }
        TriggerMode::After => {
            let mins = parse_u32(&d.amount.text, 1, 10080).ok_or("Minutes must be a number.")?;
            rule.trigger = Trigger::AfterSecs { secs: mins * 60, created: now };
            now + i64::from(mins) * 60
        }
        TriggerMode::Every => {
            let mins = parse_u32(&d.amount.text, 1, 10080).ok_or("Interval minutes must be a number.")?;
            rule.trigger = Trigger::Every { minutes: mins, anchor: now };
            now + i64::from(mins) * 60
        }
        TriggerMode::Daily => {
            let (h, m) = parse_hm(&d.time_hm.text).ok_or("Time must look like 15:00.")?;
            rule.trigger = Trigger::DailyAt { hour: h, minute: m };
            next_fire(&rule, now - 1, off).ok_or("No daily slot found.")?
        }
        TriggerMode::Weekly => {
            let (h, m) = parse_hm(&d.time_hm.text).ok_or("Time must look like 15:00.")?;
            rule.trigger = Trigger::WeeklyAt { weekday: d.weekday % 7, hour: h, minute: m };
            next_fire(&rule, now - 1, off).ok_or("No weekly slot found.")?
        }
    });

    let mut actions = Vec::new();
    if d.act_done {
        actions.push(ActionKind::Done);
    }
    if d.act_snooze {
        actions.push(ActionKind::Snooze);
    }
    if d.act_dismiss {
        actions.push(ActionKind::Dismiss);
    }
    if style == AlertStyle::ModalBlocking {
        actions.retain(|a| *a != ActionKind::Dismiss);
    }
    if style == AlertStyle::OsNotification {
        actions.clear(); // fire-and-forget: no detectable action
    }
    if actions.is_empty() && style != AlertStyle::OsNotification {
        actions.push(ActionKind::Done); // an alert must always be resolvable
    }
    rule.actions = actions;
    Ok(rule)
}

pub fn save_draft(s: &mut TaskHub) -> bool {
    let Some(d) = s.draft.take() else { return false };
    let now = now_unix();
    let off = local_offset();
    match build_rule(s, &d, now, off) {
        Ok(rule) => {
            if d.editing.is_some() && s.rule(rule.id).is_some() {
                if let Some(slot) = s.store.rules.iter_mut().find(|r| r.id == rule.id) {
                    *slot = rule;
                }
            } else {
                s.store.next_id = s.store.next_id.max(rule.id + 1);
                s.store.rules.push(rule);
            }
            s.draft = None;
            s.mark_dirty();
            tick(s, now, off);
            true
        }
        Err(e) => {
            let mut d = d;
            d.error = Some(e);
            s.draft = Some(d);
            false
        }
    }
}

pub fn delete_draft(s: &mut TaskHub) {
    if let Some(d) = s.draft.take() {
        if let Some(id) = d.editing {
            s.store.rules.retain(|r| r.id != id);
            s.mark_dirty();
        }
    }
}

fn pick_kind(s: &mut TaskHub, i: usize) {
    let k = [Kind::Reminder, Kind::Task, Kind::Ritual][i];
    if let Some(d) = &mut s.draft {
        d.kind = k;
        if k == Kind::Ritual {
            d.mode = TriggerMode::Every;
            if d.style_idx == 1 {
                d.style_idx = 4;
            }
            if d.amount.text.trim() == "30" {
                d.amount = TextEdit::new("20");
            }
        } else if d.mode == TriggerMode::Every {
            d.mode = TriggerMode::At;
        }
    }
}

fn pick_style(s: &mut TaskHub, i: usize) {
    if let Some(d) = &mut s.draft {
        d.style_idx = i;
    }
}

fn pick_trigger(s: &mut TaskHub, i: usize) {
    let m = [TriggerMode::At, TriggerMode::After, TriggerMode::Daily, TriggerMode::Weekly][i];
    if let Some(d) = &mut s.draft {
        d.mode = m;
    }
}

/// Sliding-indicator segmented control (Rune settings recipe).
pub(crate) fn seg_bar(
    key: &str,
    options: &[(&str, &str)],
    idx: usize,
    seg_w: f32,
    t: Theme,
    pick: fn(&mut TaskHub, usize),
) -> El {
    let (h, pad) = (28.0, 2.0);
    let total_w = seg_w * options.len() as f32 + pad * 2.0;
    let mut segs = row().key("segments");
    for (i, (k, label)) in options.iter().enumerate() {
        let selected = i == idx;
        segs = segs.child(
            el().key(k.to_string())
                .role("segment")
                .label(label.to_string())
                .checked(selected)
                .focusable(true)
                .size(seg_w, h - 2.0 * pad)
                .center()
                .radius(radius::SM)
                .hover(if selected { rune::Color::TRANSPARENT } else { t.hover })
                .on_press(move |s: &mut TaskHub| pick(s, i))
                .child(text(label.to_string())
                    .key("label")
                    .font(type_::LABEL)
                    .color(if selected { t.text } else { t.text_secondary })
                    .a11y_hidden()),
        );
    }
    el().key(key.to_string())
        .role("segmented")
        .size(total_w, h)
        .padding(pad)
        .radius(radius::MD)
        .fill(t.control_track)
        .motion(motion::SNAPPY)
        .child(
            el().key("indicator")
                .size(seg_w, h - 2.0 * pad)
                .absolute(pad + idx as f32 * seg_w, pad)
                .radius(radius::SM)
                .fill(t.indicator)
                .shadow(1.0, 2.0, t.shadow)
                .lead(motion::LEAD, motion::DEFAULT)
                .a11y_hidden(),
        )
        .child(segs)
}

fn field_row(key: &str, label: &str, edit: &TextEdit, t: Theme) -> El {
    row().key(format!("{key}-row")).h(36.0).gap(12.0).center_y()
        .child(text(label.to_string()).w(104.0).font(type_::LABEL).color(t.text_secondary))
        .child(el().key(key.to_string())
            .grow(1.0)
            .h(30.0)
            .center_y()
            .fill(t.control_track)
            .radius(radius::SM)
            .border(1.0, t.separator)
            .px(10.0)
            .child(text_input(edit, type_::BODY).grow(1.0)))
}

fn labeled_control(label: &str, control: El, t: Theme) -> El {
    col().gap(6.0)
        .child(text(label.to_string()).font(type_::LABEL).color(t.text_secondary))
        .child(control)
}

pub fn editor_view(s: &TaskHub, t: Theme) -> El {
    let d = s.draft.as_ref().expect("editor_view with draft");
    let kind_name = match d.kind {
        Kind::Reminder => "Reminder",
        Kind::Task => "Task",
        Kind::Ritual => "Ritual",
    };
    let mode_name = match d.mode {
        TriggerMode::At => "Today",
        TriggerMode::After => "After",
        TriggerMode::Every => "Every",
        TriggerMode::Daily => "Daily",
        TriggerMode::Weekly => "Weekly",
    };

    let mut body = col().key("editor").w_full().gap(14.0)
        .child(row().w_full().justify_between().center_y()
            .child(col().gap(1.0)
                .child(text(if d.editing.is_some() { "Edit rule" } else { "New rule" })
                    .font(TextStyle::new(16.0, 600.0)).color(t.text))
                .child(text(format!("{kind_name} · {} · {mode_name}",
                    STYLE_LABELS[d.style_idx.min(4)]))
                    .font(type_::LABEL).color(t.text_secondary)))
            .child(el().key("cancel-draft").role("button").label("Close editor")
                .focusable(true)
                .size(28.0, 28.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_track)
                .hover(t.hover)
                .on_press(|s: &mut TaskHub| s.draft = None)
                .child(text("×").font(type_::TITLE).color(t.text_secondary))));

    if let Some(e) = &d.error {
        body = body.child(row().key("draft-error").w_full().px(12.0).py(9.0).radius(radius::SM)
            .fill(rune::Color { r: 0.95, g: 0.35, b: 0.3, a: 0.14 })
            .child(text(e.clone()).font(type_::LABEL)
                .color(rune::Color { r: 0.98, g: 0.55, b: 0.5, a: 1.0 })));
    }

    // CONTENT
    body = body.child(crate::ui::section("sec-content", "CONTENT", vec![
        field_row("field-title", "Title", &d.title, t),
        field_row("field-body", "Note", &d.body, t),
    ], t));

    // KIND & SURFACE
    let kind_opts: [(&str, &str); 3] = [
        ("kind-reminder", "Reminder"),
        ("kind-task", "Task"),
        ("kind-ritual", "Ritual"),
    ];
    let kind_idx = match d.kind {
        Kind::Reminder => 0,
        Kind::Task => 1,
        Kind::Ritual => 2,
    };
    let style_opts: [(&str, &str); 5] = [
        ("style-0", "OS notif"),
        ("style-1", "Popup"),
        ("style-2", "Modal"),
        ("style-3", "Blocking"),
        ("style-4", "Break"),
    ];
    body = body.child(crate::ui::section("sec-kind", "KIND & ALERT SURFACE", vec![
        labeled_control("Kind", seg_bar("kinds", &kind_opts, kind_idx, 84.0, t, pick_kind), t),
        labeled_control("Alert surface", seg_bar("styles", &style_opts, d.style_idx.min(4), 62.0, t, pick_style), t),
    ], t));

    // WHEN
    let mut when_rows: Vec<El> = Vec::new();
    if d.kind != Kind::Ritual {
        let trig_opts: [(&str, &str); 4] = [
            ("trig-at", "Today"),
            ("trig-after", "After"),
            ("trig-daily", "Daily"),
            ("trig-weekly", "Weekly"),
        ];
        let trig_idx = match d.mode {
            TriggerMode::At => 0,
            TriggerMode::After => 1,
            TriggerMode::Daily => 2,
            TriggerMode::Weekly => 3,
            TriggerMode::Every => 0,
        };
        when_rows.push(labeled_control("Trigger",
            seg_bar("triggers", &trig_opts, trig_idx, 66.0, t, pick_trigger), t));
    }
    let when_row = match d.mode {
        TriggerMode::At => row().key("when-fields").h(36.0).gap(10.0).center_y()
            .child(text("Today at").w(104.0).font(type_::LABEL).color(t.text_secondary))
            .child(el().key("field-time").w(120.0).h(30.0).center_y()
                .fill(t.control_track).radius(radius::SM).border(1.0, t.separator).px(10.0)
                .child(text_input(&d.time_hm, type_::BODY).grow(1.0))),
        TriggerMode::After => row().key("when-fields").h(36.0).gap(10.0).center_y()
            .child(text("In").w(104.0).font(type_::LABEL).color(t.text_secondary))
            .child(el().key("field-amount").w(120.0).h(30.0).center_y()
                .fill(t.control_track).radius(radius::SM).border(1.0, t.separator).px(10.0)
                .child(text_input(&d.amount, type_::BODY).grow(1.0)))
            .child(text("minutes").font(type_::LABEL).color(t.text_secondary)),
        TriggerMode::Every => row().key("when-fields").h(36.0).gap(10.0).center_y()
            .child(text("Every").w(104.0).font(type_::LABEL).color(t.text_secondary))
            .child(el().key("field-amount").w(120.0).h(30.0).center_y()
                .fill(t.control_track).radius(radius::SM).border(1.0, t.separator).px(10.0)
                .child(text_input(&d.amount, type_::BODY).grow(1.0)))
            .child(text("minutes").font(type_::LABEL).color(t.text_secondary)),
        TriggerMode::Daily => row().key("when-fields").h(36.0).gap(10.0).center_y()
            .child(text("Daily at").w(104.0).font(type_::LABEL).color(t.text_secondary))
            .child(el().key("field-time").w(120.0).h(30.0).center_y()
                .fill(t.control_track).radius(radius::SM).border(1.0, t.separator).px(10.0)
                .child(text_input(&d.time_hm, type_::BODY).grow(1.0))),
        TriggerMode::Weekly => row().key("when-fields").h(36.0).gap(10.0).center_y()
            .child(text("Weekly on").w(104.0).font(type_::LABEL).color(t.text_secondary))
            .child(text("‹").key("weekday-prev").font(type_::TITLE).color(t.text)
                .on_press(|s: &mut TaskHub| {
                    if let Some(d) = &mut s.draft {
                        d.weekday = (d.weekday + 6) % 7;
                    }
                }))
            .child(text(WEEKDAYS[(d.weekday % 7) as usize]).key("weekday-label")
                .font(type_::BODY).color(t.text))
            .child(text("›").key("weekday-next").font(type_::TITLE).color(t.text)
                .on_press(|s: &mut TaskHub| {
                    if let Some(d) = &mut s.draft {
                        d.weekday = (d.weekday + 1) % 7;
                    }
                }))
            .child(el().key("field-time").w(120.0).h(30.0).center_y()
                .fill(t.control_track).radius(radius::SM).border(1.0, t.separator).px(10.0)
                .child(text_input(&d.time_hm, type_::BODY).grow(1.0))),
    };
    when_rows.push(when_row);
    body = body.child(crate::ui::section("sec-when", "WHEN", when_rows, t));

    // ALERT actions
    let is_os = d.style_idx == 0;
    let is_blocking = d.style_idx == 3;
    let mut alert_rows: Vec<El> = Vec::new();
    let done_row = crate::ui::setting_row("act-done-row", "Done",
        Some("Mark complete / finish the cycle"),
        crate::ui::switch_el("act-done", "Done", d.act_done && !is_os, t, |s: &mut TaskHub| {
            if let Some(d) = &mut s.draft { if d.style_idx != 0 { d.act_done = !d.act_done; } }
        }), t);
    alert_rows.push(done_row);
    // Snooze row with inline minutes field.
    let snooze_ctrl = row().key("snooze-ctrl").gap(8.0).center_y()
        .child(el().key("field-snooze").w(70.0).h(28.0).center_y()
            .fill(t.control_track).radius(radius::SM).border(1.0, t.separator).px(8.0)
            .child(text_input(&d.snooze, type_::BODY).grow(1.0)))
        .child(text("min").font(type_::LABEL).color(t.text_secondary))
        .child(crate::ui::switch_el("act-snooze", "Snooze", d.act_snooze && !is_os, t, |s: &mut TaskHub| {
            if let Some(d) = &mut s.draft { if d.style_idx != 0 { d.act_snooze = !d.act_snooze; } }
        }));
    alert_rows.push(crate::ui::setting_row("act-snooze-row", "Snooze",
        Some("Refire after this many minutes"), snooze_ctrl, t));
    if !is_blocking {
        alert_rows.push(crate::ui::setting_row("act-dismiss-row", "Dismiss",
            Some("Skip this occurrence"),
            crate::ui::switch_el("act-dismiss", "Dismiss", d.act_dismiss && !is_os, t, |s: &mut TaskHub| {
                if let Some(d) = &mut s.draft { if d.style_idx != 0 && d.style_idx != 3 { d.act_dismiss = !d.act_dismiss; } }
            }), t));
    }
    if matches!(d.style_idx, 0 | 1 | 2) {
        alert_rows.push(field_row("field-escalate", "Escalate → Blocking", &d.escalate, t));
    }
    if is_os {
        alert_rows.push(row().key("os-note").px(12.0).py(2.0)
            .child(text("OS notifications can't report Done/Snooze — the occurrence resolves after the grace window, or escalates above.")
                .font(type_::LABEL).color(t.text_secondary)));
    }
    body = body.child(crate::ui::section("sec-alert", "ALERT ACTIONS", alert_rows, t));

    // BREAK (full-screen style)
    if d.style_idx == 4 {
        let mut rows: Vec<El> = Vec::new();
        if d.kind == Kind::Ritual {
            rows.push(field_row("field-break-text", "Instruction", &d.break_text, t));
        }
        rows.push(field_row("field-break-secs", "Break length (sec)", &d.break_secs, t));
        body = body.child(crate::ui::section("sec-break", "BREAK", rows, t));
    }

    // Footer
    let mut buttons = row().key("editor-buttons").w_full().gap(8.0).center_y();
    if d.editing.is_some() {
        buttons = buttons.child(el().key("delete-rule").role("button").label("Delete rule")
            .focusable(true)
            .px(14.0).py(8.0).center().radius(radius::SM)
            .fill(rune::Color { r: 0.95, g: 0.35, b: 0.3, a: 0.12 })
            .hover(t.hover)
            .on_press(|s: &mut TaskHub| delete_draft(s))
            .child(text("Delete").font(type_::LABEL)
                .color(rune::Color { r: 0.98, g: 0.55, b: 0.5, a: 1.0 })));
    }
    buttons = buttons.child(el().grow(1.0));
    buttons = buttons.child(el().key("cancel-draft-btn").role("button").label("Cancel")
        .focusable(true)
        .px(14.0).py(8.0).center().radius(radius::SM)
        .fill(t.control_track)
        .hover(t.hover)
        .on_press(|s: &mut TaskHub| s.draft = None)
        .child(text("Cancel").font(type_::LABEL).color(t.text)));
    buttons = buttons.child(el().key("save-rule").role("button").label("Save rule")
        .focusable(true)
        .px(20.0).py(8.0).center().radius(radius::SM)
        .fill(tok::accent(0, true))
        .shadow(2.0, 10.0, t.shadow_soft)
        .hover(t.hover)
        .on_press(|s: &mut TaskHub| {
            save_draft(s);
        })
        .child(text("Save").font(type_::LABEL).color(t.knob)));
    body = body.child(buttons);

    body.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0)
}

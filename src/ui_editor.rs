//! Rule editor: a morphing form over `Draft`, plus save/delete translation
//! into a validated `AlertRule`. All parsing/validation happens here so the
//! model stays pure.

use crate::alert::tick;
use crate::model::*;
use crate::state::TaskHub;
use rune::tok::{self, Theme, radius, type_};
use rune::{El, ScrollSpec, TextEdit, col, el, row, text, text_input};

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

fn seg<F: Fn(&mut TaskHub) + 'static>(key: &str, label: &str, selected: bool, t: Theme, f: F) -> El {
    el().key(key.to_string())
        .role("segment")
        .label(label)
        .checked(selected)
        .focusable(true)
        .px(10.0)
        .py(5.0)
        .center()
        .radius(radius::SM)
        .fill(if selected { tok::accent(0, true) } else { t.control_track })
        .hover(t.hover)
        .on_press(f)
        .child(text(label.to_string())
            .font(type_::LABEL)
            .color(if selected { t.knob } else { t.text_secondary }))
}

fn field(key: &str, label: &str, edit: &TextEdit, t: Theme, width: f32) -> El {
    col().w(width).gap(4.0)
        .child(text(label.to_string()).font(type_::LABEL).color(t.text_secondary))
        .child(el().key(key.to_string())
            .fill(t.control_track)
            .radius(radius::SM)
            .px(10.0)
            .py(6.0)
            .child(text_input(edit, type_::BODY).grow(1.0)))
}

pub fn editor_view(s: &TaskHub, t: Theme) -> El {
    let d = s.draft.as_ref().expect("editor_view with draft");
    let now = now_unix();
    let _ = now;
    let mut body = col().key("editor").w_full().gap(10.0).padding(14.0)
        .radius(radius::MD)
        .fill(t.card)
        .scroll(ScrollSpec::default()).grow(1.0).min_h(0.0).clip_rounded(radius::MD)
        .child(row().w_full().justify_between().center_y()
            .child(text(if d.editing.is_some() { "Edit rule" } else { "New rule" })
                .font(type_::TITLE).color(t.text))
            .child(text("×")
                .key("cancel-draft")
                .font(type_::TITLE)
                .color(t.text_secondary)
                .on_press(|s: &mut TaskHub| s.draft = None)));

    if let Some(e) = &d.error {
        body = body.child(text(e.clone()).key("draft-error").font(type_::LABEL)
            .color(rune::Color { r: 0.95, g: 0.45, b: 0.4, a: 1.0 }));
    }

    body = body.child(field("field-title", "Title", &d.title, t, 340.0));
    body = body.child(field("field-body", "Note (optional)", &d.body, t, 340.0));

    // Kind segmented.
    let kinds: [(Kind, &str, &str); 3] = [
        (Kind::Reminder, "kind-reminder", "Reminder"),
        (Kind::Task, "kind-task", "Task"),
        (Kind::Ritual, "kind-ritual", "Ritual"),
    ];
    let mut kind_row = row().key("kinds").gap(6.0);
    for (k, key, label) in kinds {
        let cur = d.kind;
        kind_row = kind_row.child(seg(key, label, cur == k, t, move |s: &mut TaskHub| {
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
        }));
    }
    body = body.child(col().gap(4.0)
        .child(text("Kind").font(type_::LABEL).color(t.text_secondary))
        .child(kind_row));

    // Style segmented.
    let mut style_row = row().key("styles").gap(6.0);
    for (i, label) in STYLE_LABELS.iter().enumerate() {
        let key = format!("style-{i}");
        style_row = style_row.child(seg(&key, label, d.style_idx == i, t, move |s: &mut TaskHub| {
            if let Some(d) = &mut s.draft {
                d.style_idx = i;
            }
        }));
    }
    body = body.child(col().gap(4.0)
        .child(text("Alert surface").font(type_::LABEL).color(t.text_secondary))
        .child(style_row));

    // Trigger controls, morphing by mode.
    let mut trig = row().key("trigger-fields").gap(8.0).center_y();
    match d.mode {
        TriggerMode::At => {
            trig = trig.child(text("Today at").key("trig-word").font(type_::BODY).color(t.text_secondary))
                .child(field("field-time", "Time", &d.time_hm, t, 90.0));
        }
        TriggerMode::After => {
            trig = trig.child(text("In").key("trig-word").font(type_::BODY).color(t.text_secondary))
                .child(field("field-amount", "Minutes", &d.amount, t, 90.0));
        }
        TriggerMode::Every => {
            trig = trig.child(text("Every").key("trig-word").font(type_::BODY).color(t.text_secondary))
                .child(field("field-amount", "Minutes", &d.amount, t, 90.0))
                .child(text("minutes").key("trig-unit").font(type_::BODY).color(t.text_secondary));
        }
        TriggerMode::Daily => {
            trig = trig.child(text("Daily at").key("trig-word").font(type_::BODY).color(t.text_secondary))
                .child(field("field-time", "Time", &d.time_hm, t, 90.0));
        }
        TriggerMode::Weekly => {
            let wd = d.weekday as usize % 7;
            trig = trig.child(text("Weekly").key("trig-word").font(type_::BODY).color(t.text_secondary))
                .child(text("‹").key("weekday-prev").font(type_::TITLE).color(t.text)
                    .on_press(|s: &mut TaskHub| {
                        if let Some(d) = &mut s.draft {
                            d.weekday = (d.weekday + 6) % 7;
                        }
                    }))
                .child(text(WEEKDAYS[wd]).key("weekday-label").font(type_::BODY).color(t.text))
                .child(text("›").key("weekday-next").font(type_::TITLE).color(t.text)
                    .on_press(|s: &mut TaskHub| {
                        if let Some(d) = &mut s.draft {
                            d.weekday = (d.weekday + 1) % 7;
                        }
                    }))
                .child(field("field-time", "Time", &d.time_hm, t, 90.0));
        }
    }
    body = body.child(col().gap(4.0)
        .child(text("When").font(type_::LABEL).color(t.text_secondary))
        .child(trig));

    // Trigger-mode segmented for non-Rituals.
    if d.kind != Kind::Ritual {
        let modes: [(TriggerMode, &str, &str); 4] = [
            (TriggerMode::At, "trig-at", "Today"),
            (TriggerMode::After, "trig-after", "After"),
            (TriggerMode::Daily, "trig-daily", "Daily"),
            (TriggerMode::Weekly, "trig-weekly", "Weekly"),
        ];
        let mut mrow = row().key("triggers").gap(6.0);
        for (m, key, label) in modes {
            let cur = d.mode;
            mrow = mrow.child(seg(key, label, cur == m, t, move |s: &mut TaskHub| {
                if let Some(d) = &mut s.draft {
                    d.mode = m;
                }
            }));
        }
        body = body.child(mrow);
    }

    // Action toggles.
    let is_os = d.style_idx == 0;
    let is_blocking = d.style_idx == 3;
    let mut act_row = row().key("actions").gap(6.0);
    act_row = act_row.child(seg("act-done", "Done", d.act_done && !is_os, t, |s: &mut TaskHub| {
        if let Some(d) = &mut s.draft {
            if d.style_idx != 0 {
                d.act_done = !d.act_done;
            }
        }
    }));
    act_row = act_row.child(seg("act-snooze", "Snooze", d.act_snooze && !is_os, t, |s: &mut TaskHub| {
        if let Some(d) = &mut s.draft {
            if d.style_idx != 0 {
                d.act_snooze = !d.act_snooze;
            }
        }
    }));
    if !is_blocking {
        act_row = act_row.child(seg("act-dismiss", "Dismiss", d.act_dismiss && !is_os, t, |s: &mut TaskHub| {
            if let Some(d) = &mut s.draft {
                if d.style_idx != 0 {
                    d.act_dismiss = !d.act_dismiss;
                }
            }
        }));
    }
    body = body.child(col().gap(4.0)
        .child(text(if is_os {
            "Actions (OS notifications are set from the list)".to_string()
        } else {
            "Actions".to_string()
        }).font(type_::LABEL).color(t.text_secondary))
        .child(act_row));

    // Numbers row: snooze / escalate / break length.
    let mut nums = row().key("numbers").gap(8.0);
    if d.act_snooze && !is_os {
        nums = nums.child(field("field-snooze", "Snooze (min)", &d.snooze, t, 110.0));
    }
    if matches!(d.style_idx, 0 | 1 | 2) {
        nums = nums.child(field("field-escalate", "Escalate after (min, blank = never)", &d.escalate, t, 190.0));
    }
    if d.style_idx == 4 {
        nums = nums.child(field("field-break-secs", "Break (sec)", &d.break_secs, t, 110.0));
    }
    body = body.child(nums);

    if d.kind == Kind::Ritual {
        body = body.child(field("field-break-text", "Break instruction", &d.break_text, t, 340.0));
    }

    let mut buttons = row().key("editor-buttons").gap(8.0).center_y()
        .child(el().key("save-rule").focusable(true).role("button").label("Save")
            .px(16.0).py(7.0).center().radius(radius::SM)
            .fill(tok::accent(0, true))
            .hover(t.hover)
            .on_press(|s: &mut TaskHub| {
                save_draft(s);
            })
            .child(text("Save").font(type_::LABEL).color(t.knob)));
    if d.editing.is_some() {
        buttons = buttons.child(text("Delete")
            .key("delete-rule")
            .font(type_::LABEL)
            .color(rune::Color { r: 0.95, g: 0.45, b: 0.4, a: 1.0 })
            .on_press(|s: &mut TaskHub| delete_draft(s)));
    }
    body = body.child(buttons);
    body
}

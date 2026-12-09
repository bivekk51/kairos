//! Rule editor: a morphing form over `Draft`, plus save/delete translation
//! into a validated `AlertRule`. All parsing/validation happens here so the
//! model stays pure.

use crate::alert::tick;
use crate::model::*;
use crate::state::TaskHub;
use rune::{El, ScrollSpec, TextEdit, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Field, Kit, SegmentedControl, TextInput};

pub const STYLE_LABELS: [&str; 5] = ["OS", "Popup", "Modal", "Block", "Break"];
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

fn text_field<F>(
    key: &str,
    label: &str,
    placeholder: &str,
    initial: &TextEdit,
    on_edit: F,
    suffix: Option<&str>,
    k: &Kit,
) -> El
where
    F: Fn(&mut TaskHub) -> &mut TextEdit + 'static,
{
    let input = TextInput::new(initial)
        .placeholder(placeholder.to_string())
        .on_edit(on_edit)
        .build(k)
        .key(key.to_string());
    let mut f = Field::new().label(label.to_string()).control(input);
    if let Some(suf) = suffix {
        f = f.suffix(suf.to_string());
    }
    f.build(k)
}

fn labeled_control(label: &str, control: El, k: &Kit) -> El {
    col().gap(6.0)
        .child(text(label.to_string()).font(k.ty.small_medium).color(k.c.text_muted))
        .child(control)
}

pub fn editor_view(s: &TaskHub, k: &Kit) -> El {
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
                    .font(TextStyle::new(16.0, 600.0)).color(k.c.text_base))
                .child(text(format!("{kind_name} · {} · {mode_name}",
                    STYLE_LABELS[d.style_idx.min(4)]))
                    .font(k.ty.caption()).color(k.c.text_muted)))
            .child(Button::new("×")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut TaskHub| s.draft = None)
                .build(k)
                .key("cancel-draft")));

    if let Some(e) = &d.error {
        body = body.child(row().key("draft-error").w_full().px(12.0).py(9.0).radius(k.radius.md)
            .fill(k.c.danger.bg)
            .border(1.0, k.c.danger.border)
            .child(text(e.clone()).font(k.ty.small_medium).color(k.c.danger.fg)));
    }

    // CONTENT
    body = body.child(crate::ui::section("sec-content", "CONTENT", vec![
        text_field("field-title", "Title", "e.g. Drink water", &d.title,
            |s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").title, None, k),
        text_field("field-body", "Note", "Optional note…", &d.body,
            |s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").body, None, k),
    ], k));

    // KIND & SURFACE
    let kind_idx = match d.kind {
        Kind::Reminder => 0,
        Kind::Task => 1,
        Kind::Ritual => 2,
    };
    body = body.child(crate::ui::section("sec-kind", "KIND & ALERT SURFACE", vec![
        labeled_control("Kind",
            SegmentedControl::new(&["Reminder", "Task", "Ritual"], Some(kind_idx))
                .width(Some(260.0))
                .on_pick(|s: &mut TaskHub, i, _tx| pick_kind(s, i))
                .build(k)
                .key("kinds"), k),
        labeled_control("Alert surface",
            SegmentedControl::new(&STYLE_LABELS, Some(d.style_idx.min(4)))
                .width(Some(348.0))
                .on_pick(|s: &mut TaskHub, i, _tx| pick_style(s, i))
                .build(k)
                .key("styles"), k),
    ], k));

    // WHEN
    let mut when_rows: Vec<El> = Vec::new();
    if d.kind != Kind::Ritual {
        let trig_idx = match d.mode {
            TriggerMode::At => 0,
            TriggerMode::After => 1,
            TriggerMode::Daily => 2,
            TriggerMode::Weekly => 3,
            TriggerMode::Every => 0,
        };
        when_rows.push(labeled_control("Trigger",
            SegmentedControl::new(&["Today", "After", "Daily", "Weekly"], Some(trig_idx))
                .width(Some(280.0))
                .on_pick(|s: &mut TaskHub, i, _tx| pick_trigger(s, i))
                .build(k)
                .key("triggers"), k));
    }
    let time_field = |k: &Kit, d: &Draft| {
        text_field("field-time", "Time", "09:00", &d.time_hm,
            |s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").time_hm, None, k)
    };
    match d.mode {
        TriggerMode::At => when_rows.push(
            text_field("field-time", "Today at", "09:00", &d.time_hm,
                |s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").time_hm, None, k)),
        TriggerMode::After => when_rows.push(
            text_field("field-amount", "In", "30", &d.amount,
                |s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").amount, Some("minutes"), k)),
        TriggerMode::Every => when_rows.push(
            text_field("field-amount", "Every", "20", &d.amount,
                |s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").amount, Some("minutes"), k)),
        TriggerMode::Daily => when_rows.push(
            text_field("field-time", "Daily at", "09:00", &d.time_hm,
                |s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").time_hm, None, k)),
        TriggerMode::Weekly => {
            let wd = (d.weekday % 7) as usize;
            let chip = |key: &str, glyph: &str, prev: bool, k: &Kit| {
                row().key(key.to_string())
                    .child(el().size(28.0, 28.0).radius(k.radius.md).fill(k.c.layer_02)
                        .border(1.0, k.c.border_weak).center()
                        .role("button").label(glyph.to_string()).focusable(true)
                        .hover(k.c.hover).press_scale(0.95)
                        .on_press(move |s: &mut TaskHub| {
                            if let Some(d) = &mut s.draft {
                                d.weekday = if prev { (d.weekday + 6) % 7 } else { (d.weekday + 1) % 7 };
                            }
                        })
                        .child(text(glyph.to_string()).font(k.ty.ui_medium).color(k.c.text_base)))
            };
            when_rows.push(col().gap(6.0)
                .child(text("Weekly on").font(k.ty.small_medium).color(k.c.text_muted))
                .child(row().key("weekday-row").gap(8.0).center_y()
                    .child(chip("weekday-prev", "‹", true, k))
                    .child(text(WEEKDAYS[wd]).key("weekday-label").w(44.0).center()
                        .font(k.ty.ui).color(k.c.text_base))
                    .child(chip("weekday-next", "›", false, k)))
                .child(time_field(k, d)));
        }
    }
    body = body.child(crate::ui::section("sec-when", "WHEN", when_rows, k));

    // ALERT ACTIONS
    let is_os = d.style_idx == 0;
    let is_blocking = d.style_idx == 3;
    let mut alert_rows: Vec<El> = Vec::new();
    alert_rows.push(crate::ui::setting_row("act-done-row", "Done",
        Some("Mark complete / finish the cycle"),
        crate::ui::switch_el("act-done", d.act_done && !is_os, k, |s: &mut TaskHub| {
            if let Some(d) = &mut s.draft { if d.style_idx != 0 { d.act_done = !d.act_done; } }
        }), k));
    let snooze_ctrl = row().key("snooze-ctrl").gap(8.0).center_y()
        .child(TextInput::new(&d.snooze)
            .placeholder("10".to_string())
            .on_edit(|s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").snooze)
            .build(k)
            .w(64.0)
            .key("field-snooze"))
        .child(text("min").font(k.ty.caption()).color(k.c.text_muted))
        .child(crate::ui::switch_el("act-snooze", d.act_snooze && !is_os, k, |s: &mut TaskHub| {
            if let Some(d) = &mut s.draft { if d.style_idx != 0 { d.act_snooze = !d.act_snooze; } }
        }));
    alert_rows.push(crate::ui::setting_row("act-snooze-row", "Snooze",
        Some("Refire after this many minutes"), snooze_ctrl, k));
    if !is_blocking {
        alert_rows.push(crate::ui::setting_row("act-dismiss-row", "Dismiss",
            Some("Skip this occurrence"),
            crate::ui::switch_el("act-dismiss", d.act_dismiss && !is_os, k, |s: &mut TaskHub| {
                if let Some(d) = &mut s.draft { if d.style_idx != 0 && d.style_idx != 3 { d.act_dismiss = !d.act_dismiss; } }
            }), k));
    }
    if matches!(d.style_idx, 0 | 1 | 2) {
        alert_rows.push(text_field("field-escalate", "Escalate to blocking after", "Blank = never", &d.escalate,
            |s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").escalate, Some("minutes"), k));
    }
    if is_os {
        alert_rows.push(row().key("os-note").h(36.0).px(12.0).center_y()
            .child(text("OS notifications can't report Done/Snooze — the occurrence resolves after the grace window, or escalates above.")
                .font(k.ty.caption()).color(k.c.text_muted)));
    }
    body = body.child(crate::ui::section("sec-alert", "ALERT ACTIONS", alert_rows, k));

    // BREAK (full-screen style)
    if d.style_idx == 4 {
        let mut rows: Vec<El> = Vec::new();
        if d.kind == Kind::Ritual {
            rows.push(text_field("field-break-text", "Instruction", "Look away…", &d.break_text,
                |s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").break_text, None, k));
        }
        rows.push(text_field("field-break-secs", "Break length", "20", &d.break_secs,
            |s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").break_secs, Some("seconds"), k));
        body = body.child(crate::ui::section("sec-break", "BREAK", rows, k));
    }

    // Footer
    let mut buttons = row().key("editor-buttons").w_full().gap(8.0).center_y();
    if d.editing.is_some() {
        buttons = buttons.child(Button::new("Delete")
            .variant(ButtonVariant::Danger)
            .on_press(|s: &mut TaskHub| delete_draft(s))
            .build(k)
            .key("delete-rule"));
    }
    buttons = buttons.child(el().grow(1.0));
    buttons = buttons.child(Button::new("Cancel")
        .variant(ButtonVariant::Ghost)
        .on_press(|s: &mut TaskHub| s.draft = None)
        .build(k)
        .key("cancel-draft-btn"));
    buttons = buttons.child(Button::new("Save")
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Large)
        .on_press(|s: &mut TaskHub| {
            save_draft(s);
        })
        .build(k)
        .key("save-rule"));
    body = body.child(buttons);

    body.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0)
}

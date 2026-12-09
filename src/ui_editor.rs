//! Rule editor: a morphing form over `Draft`, plus save/delete translation
//! into a validated `AlertRule`. All parsing/validation happens here so the
//! model stays pure.

use crate::alert::tick;
use crate::model::*;
use crate::state::TaskHub;
use rune::{El, ScrollSpec, TextEdit, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, SegmentedControl, TextInput};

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
            s.last_saved = Some(now);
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

fn toggle_done(s: &mut TaskHub) {
    if let Some(d) = &mut s.draft {
        if d.style_idx != 0 {
            d.act_done = !d.act_done;
        }
    }
}

fn toggle_dismiss(s: &mut TaskHub) {
    if let Some(d) = &mut s.draft {
        if d.style_idx != 0 && d.style_idx != 3 {
            d.act_dismiss = !d.act_dismiss;
        }
    }
}

pub const SURFACE_NAMES: [&str; 5] = ["OS notification", "Popup", "Modal", "Blocking", "Full-screen break"];
const SURFACE_DESCS: [&str; 5] = [
    "System banner at the corner of your screen",
    "Small card that fades away on its own",
    "Asks you to respond, easy to dismiss",
    "Blocks the screen until you finish",
    "Full-screen pause with a countdown",
];

fn draft_summary(d: &Draft) -> String {
    let kind = match d.kind {
        Kind::Reminder => "Reminder",
        Kind::Task => "Task",
        Kind::Ritual => "Ritual",
    };
    let trig = match d.mode {
        TriggerMode::At => format!("Today {}", d.time_hm.text.trim()),
        TriggerMode::After => format!("In {} min", d.amount.text.trim()),
        TriggerMode::Every => format!("Every {} min", d.amount.text.trim()),
        TriggerMode::Daily => format!("Daily {}", d.time_hm.text.trim()),
        TriggerMode::Weekly => format!("{} {}", WEEKDAYS[(d.weekday % 7) as usize], d.time_hm.text.trim()),
    };
    format!("{kind} · {} · {trig}", SURFACE_NAMES[d.style_idx.min(4)])
}

/// Fire the currently-selected surface with the draft's content (occ 0 =
/// preview: never touches rules, timers, or history).
fn preview_draft(s: &mut TaskHub) {
    if s.foreground.is_some() {
        return;
    }
    let Some(d) = &s.draft else { return };
    let now = now_unix();
    let style = d.style();
    let title = {
        let t = d.title.text.trim();
        if t.is_empty() {
            match d.kind {
                Kind::Reminder => "Reminder preview",
                Kind::Task => "Task preview",
                Kind::Ritual => "Ritual preview",
            }
            .to_string()
        } else {
            t.to_string()
        }
    };
    if style == AlertStyle::OsNotification {
        if s.notify_enabled {
            crate::ui_surfaces::post_notification(0, &title, d.body.text.trim());
        }
        return;
    }
    let mut actions: Vec<ActionKind> = Vec::new();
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
        if !actions.contains(&ActionKind::Done) {
            actions.insert(0, ActionKind::Done);
        }
        if !actions.contains(&ActionKind::Snooze) {
            actions.push(ActionKind::Snooze);
        }
    }
    if actions.is_empty() {
        actions.push(ActionKind::Done);
    }
    let cap = i64::from(s.store.settings.hard_cap_min.max(1)) * 60;
    s.foreground = Some(crate::alert::ActiveAlert {
        occ: 0,
        rule_id: d.editing.unwrap_or(0),
        style,
        scheduled_fire: now,
        shown_at: now,
        escalate_at: None,
        hardcap_at: (style == AlertStyle::ModalBlocking).then_some(now + cap),
        break_end: match style {
            AlertStyle::FullscreenBreak { break_secs } => Some(now + i64::from(break_secs)),
            _ => None,
        },
        escalated: false,
        hardcap_used: false,
        title,
        body: d.body.text.clone(),
        break_text: d.break_text.text.clone(),
        actions,
        snooze_mins: parse_u32(&d.snooze.text, 1, 1440).unwrap_or(s.store.settings.default_snooze_mins),
    });
    s.fx.open_alert = true;
    s.alert_window_open = true;
}

fn surface_diagram(i: usize, k: &Kit) -> El {
    let rect = |w: f32, h: f32, fill: rune::Color| {
        el().w(w).h(h).radius(4.0).fill(fill).border(1.0, k.c.border_weak)
    };
    match i {
        0 => el().w(44.0).h(32.0).center().child(
            col().gap(3.0)
                .child(rect(26.0, 12.0, k.c.layer_03))
                .child(row().w(26.0).justify_end()
                    .child(el().w(10.0).h(4.0).radius(2.0).fill(k.c.bg_accent))),
        ),
        1 => el().w(44.0).h(32.0).center().child(
            el().w(24.0).h(15.0).radius(4.0).fill(k.c.bg_accent)),
        2 => el().w(44.0).h(32.0).center().child(
            el().w(38.0).h(26.0).radius(4.0).fill(k.c.scrim).center()
                .child(rect(20.0, 14.0, k.c.layer_03))),
        3 => el().w(44.0).h(32.0).center().child(
            el().w(38.0).h(26.0).radius(4.0).fill(k.c.scrim).center()
                .child(rect(20.0, 14.0, k.c.layer_03))
                .child(rune::icon(k.glyph.lock, 12.0).color(k.c.bg_accent).absolute(13.0, 6.0))),
        _ => el().w(44.0).h(32.0).center().child(
            el().w(38.0).h(26.0).radius(4.0).fill(k.c.bg_deep).border(1.0, k.c.bg_accent).center()
                .child(el().w(12.0).h(12.0).radius(6.0).border(2.0, k.c.bg_accent))),
    }
}

fn surface_card(i: usize, selected: bool, k: &Kit) -> El {
    row().key(format!("surface-{i}"))
        .h(56.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .radius(k.radius.lg)
        .fill(if selected { k.c.layer_02 } else { rune::Color::TRANSPARENT })
        .border(1.0, if selected { k.c.border_focus } else { k.c.border_weak })
        .hover(k.c.hover)
        .press_scale(0.99)
        .focusable(true)
        .role("radio")
        .label(SURFACE_NAMES[i])
        .checked(selected)
        .on_press(move |s: &mut TaskHub| pick_style(s, i))
        .child(el().w(44.0).h(32.0).shrink().center().child(surface_diagram(i, k)))
        .child(col().gap(1.0).grow(1.0).min_w(0.0)
            .child(text(SURFACE_NAMES[i]).font(TextStyle::new(13.0, 600.0)).color(k.c.text_base))
            .child(text(SURFACE_DESCS[i]).font(k.ty.caption()).color(k.c.text_muted).truncate()))
        .child(el().size(18.0, 18.0).radius(9.0)
            .border(1.0, if selected { k.c.bg_accent } else { k.c.border_strong })
            .center()
            .child(el().size(8.0, 8.0).radius(4.0)
                .fill(if selected { k.c.bg_accent } else { rune::Color::TRANSPARENT })))
}

fn field_label(text_: &str, k: &Kit) -> El {
    text(text_.to_string())
        .font(TextStyle::new(13.0, 500.0))
        .color(k.c.text_muted)
}

fn form_row(key: &str, label: &str, control: El, k: &Kit) -> El {
    row().key(key.to_string())
        .h(44.0)
        .px(12.0)
        .gap(16.0)
        .center_y()
        .child(field_label(label, k).w(132.0).shrink())
        .child(control.grow(1.0).min_w(0.0))
}

fn sentence_row(key: &str, parts: Vec<El>, _k: &Kit) -> El {
    let mut r = row().key(key.to_string()).h(44.0).px(12.0).gap(8.0).center_y();
    for p in parts {
        r = r.child(p);
    }
    r
}

fn word(text_: &str, k: &Kit) -> El {
    text(text_.to_string()).font(TextStyle::new(13.0, 500.0)).color(k.c.text_muted)
}

pub fn editor_view(s: &TaskHub, k: &Kit) -> El {
    let d = s.draft.as_ref().expect("editor_view with draft");
    let is_os = d.style_idx == 0;
    let is_blocking = d.style_idx == 3;
    let is_break = d.style_idx == 4;

    let header = row().w_full().gap(8.0).center_y()
        .child(col().gap(1.0)
            .child(text(if d.editing.is_some() { "Edit rule" } else { "New rule" })
                .font(TextStyle::new(16.0, 600.0)).color(k.c.text_base))
            .child(text(draft_summary(d)).font(k.ty.caption()).color(k.c.text_muted)))
        .child(Button::new("×")
            .variant(ButtonVariant::Ghost)
            .on_press(|s: &mut TaskHub| s.draft = None)
            .build(k)
            .key("cancel-draft"));

    let mut scroll = col().key("editor-scroll").w_full().grow(1.0).min_w(0.0).min_h(0.0).gap(24.0)
        .scroll(ScrollSpec::default());

    if let Some(e) = &d.error {
        scroll = scroll.child(row().key("draft-error").w_full().px(12.0).py(9.0).radius(k.radius.md)
            .fill(k.c.danger.bg)
            .border(1.0, k.c.danger.border)
            .child(text(e.clone()).font(k.ty.small_medium).color(k.c.danger.fg)));
    }

    // CONTENT
    scroll = scroll.child(crate::ui::section("sec-content", "Content", vec![
        form_row("row-title", "Title",
            TextInput::new(&d.title)
                .placeholder("e.g. Drink water".to_string())
                .on_edit(|s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").title)
                .build(k)
                .key("field-title"), k),
        form_row("row-note", "Note",
            TextInput::new(&d.body)
                .placeholder("Optional note…".to_string())
                .on_edit(|s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").body)
                .build(k)
                .key("field-body"), k),
    ], k));

    // KIND & ALERT SURFACE (surface cards; break settings live right below)
    let kind_idx = match d.kind {
        Kind::Reminder => 0,
        Kind::Task => 1,
        Kind::Ritual => 2,
    };
    let mut surface_rows: Vec<El> = vec![
        col().key("kind-row").px(12.0).gap(6.0)
            .child(field_label("Kind", k))
            .child(SegmentedControl::new(&["Reminder", "Task", "Ritual"], Some(kind_idx))
                .width(Some(260.0))
                .on_pick(|s: &mut TaskHub, i, _tx| pick_kind(s, i))
                .build(k)
                .key("kinds")),
        col().key("surface-cards").px(12.0).gap(8.0)
            .child(field_label("Alert surface", k))
            .child(col().gap(8.0).children(
                (0..5).map(|i| surface_card(i, d.style_idx == i, k)).collect::<Vec<_>>(),
            ))
            .child(row().w_full().justify_between().center_y()
                .child(text("See exactly what you'll get.")
                    .font(k.ty.caption()).color(k.c.text_muted))
                .child(Button::new("Preview")
                    .variant(ButtonVariant::Ghost)
                    .on_press(|s: &mut TaskHub| preview_draft(s))
                    .build(k)
                    .key("preview-surface"))),
    ];
    if is_break {
        surface_rows.push(form_row("row-break-len", "Break length",
            row().gap(8.0).center_y()
                .child(TextInput::new(&d.break_secs)
                    .placeholder("20".to_string())
                    .on_edit(|s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").break_secs)
                    .build(k)
                    .w(90.0)
                    .key("field-break-secs"))
                .child(text("seconds").font(k.ty.caption()).color(k.c.text_muted)), k));
        if d.kind == Kind::Ritual {
            surface_rows.push(form_row("row-break-text", "Instruction",
                TextInput::new(&d.break_text)
                    .placeholder("Look away…".to_string())
                    .on_edit(|s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").break_text)
                    .build(k)
                    .key("field-break-text"), k));
        }
    }
    scroll = scroll.child(crate::ui::section("sec-kind", "Kind & alert surface", surface_rows, k));

    // WHEN — one inline sentence per mode.
    let mut when_rows: Vec<El> = Vec::new();
    if d.kind != Kind::Ritual {
        let trig_idx = match d.mode {
            TriggerMode::At => 0,
            TriggerMode::After => 1,
            TriggerMode::Daily => 2,
            TriggerMode::Weekly => 3,
            TriggerMode::Every => 0,
        };
        when_rows.push(col().key("trigger-row").px(12.0).gap(6.0)
            .child(field_label("Trigger", k))
            .child(SegmentedControl::new(&["Today", "After", "Daily", "Weekly"], Some(trig_idx))
                .width(Some(280.0))
                .on_pick(|s: &mut TaskHub, i, _tx| pick_trigger(s, i))
                .build(k)
                .key("triggers")));
    }
    let time_input = |k: &Kit, d: &Draft, w: f32| {
        TextInput::new(&d.time_hm)
            .placeholder("09:00".to_string())
            .on_edit(|s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").time_hm)
            .build(k)
            .w(w)
            .key("field-time")
    };
    let amount_input = |k: &Kit, d: &Draft, w: f32| {
        TextInput::new(&d.amount)
            .placeholder("20".to_string())
            .on_edit(|s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").amount)
            .build(k)
            .w(w)
            .key("field-amount")
    };
    match d.mode {
        TriggerMode::At => when_rows.push(sentence_row("when-at", vec![
            word("Today at", k), time_input(k, d, 110.0),
        ], k)),
        TriggerMode::After => when_rows.push(sentence_row("when-after", vec![
            word("In", k), amount_input(k, d, 80.0),
            text("minutes").font(k.ty.caption()).color(k.c.text_muted),
        ], k)),
        TriggerMode::Every => when_rows.push(sentence_row("when-every", vec![
            word("Every", k), amount_input(k, d, 80.0),
            text("minutes").font(k.ty.caption()).color(k.c.text_muted),
        ], k)),
        TriggerMode::Daily => when_rows.push(sentence_row("when-daily", vec![
            word("Daily at", k), time_input(k, d, 110.0),
        ], k)),
        TriggerMode::Weekly => {
            let wd = (d.weekday % 7) as usize;
            let chip = |key: &str, glyph: &str, prev: bool, k: &Kit| {
                el().key(key.to_string()).size(28.0, 28.0).radius(k.radius.md)
                    .fill(k.c.layer_02).border(1.0, k.c.border_weak).center()
                    .role("button").label(glyph.to_string()).focusable(true)
                    .hover(k.c.hover).press_scale(0.95)
                    .on_press(move |s: &mut TaskHub| {
                        if let Some(d) = &mut s.draft {
                            d.weekday = if prev { (d.weekday + 6) % 7 } else { (d.weekday + 1) % 7 };
                        }
                    })
                    .child(text(glyph.to_string()).font(k.ty.ui_medium).color(k.c.text_base))
            };
            when_rows.push(sentence_row("when-weekly", vec![
                word("Weekly on", k),
                chip("weekday-prev", "‹", true, k),
                text(WEEKDAYS[wd]).key("weekday-label").w(48.0).center()
                    .font(k.ty.ui).color(k.c.text_base),
                chip("weekday-next", "›", false, k),
                word("at", k),
                time_input(k, d, 110.0),
            ], k));
        }
    }
    scroll = scroll.child(crate::ui::section("sec-when", "When", when_rows, k));

    // ALERT ACTIONS
    let mut alert_rows: Vec<El> = Vec::new();
    alert_rows.push(crate::ui::setting_row("act-done-row", "Done",
        Some("Mark it complete"),
        crate::ui::visual_switch("act-done", d.act_done && !is_os, k), k, Some(toggle_done)));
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
        Some("Remind me again later"), snooze_ctrl, k, None));
    if !is_blocking {
        alert_rows.push(crate::ui::setting_row("act-dismiss-row", "Dismiss",
            Some("Skip this one time"),
            crate::ui::visual_switch("act-dismiss", d.act_dismiss && !is_os, k), k, Some(toggle_dismiss)));
    }
    if is_break && !d.act_dismiss {
        alert_rows.push(row().key("strict-note").h(36.0).px(12.0).center_y()
            .child(text("Strict break — this break can't be skipped.")
                .font(TextStyle::new(13.0, 500.0)).color(k.c.warning.fg)));
    }
    if matches!(d.style_idx, 0 | 1 | 2) {
        alert_rows.push(crate::ui::setting_row("escalate-row", "Escalate to blocking",
            Some("If ignored — popup, modal and OS alerts only"),
            row().gap(8.0).center_y()
                .child(TextInput::new(&d.escalate)
                    .placeholder("Blank = never".to_string())
                    .on_edit(|s: &mut TaskHub| &mut s.draft.as_mut().expect("draft").escalate)
                    .build(k)
                    .w(110.0)
                    .key("field-escalate"))
                .child(text("minutes").font(k.ty.caption()).color(k.c.text_muted)), k, None));
    }
    if is_os {
        alert_rows.push(row().key("os-note").h(36.0).px(12.0).center_y()
            .child(text("OS notifications can't report Done or Snooze — manage the rule from the list.")
                .font(k.ty.caption()).color(k.c.text_muted)));
    }
    scroll = scroll.child(crate::ui::section("sec-alert", "Alert actions", alert_rows, k));

    // Sticky footer: Delete | Discard | Save always visible.
    let mut buttons = row().key("editor-buttons").w_full().gap(8.0).center_y();
    if d.editing.is_some() {
        buttons = buttons.child(Button::new("Delete")
            .variant(ButtonVariant::Danger)
            .on_press(|s: &mut TaskHub| delete_draft(s))
            .build(k)
            .key("delete-rule"));
    }
    buttons = buttons.child(el().grow(1.0));
    buttons = buttons.child(Button::new("Discard")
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
    let footer = col().key("editor-footer").w_full()
        .child(el().w_full().h(1.0).fill(k.c.border_weak))
        .child(row().px(12.0).py(10.0).child(buttons));

    col().key("editor").w_full().grow(1.0).min_w(0.0).min_h(0.0).max_w(600.0).gap(12.0)
        .child(header)
        .child(scroll)
        .child(footer)
}

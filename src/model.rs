//! Pure core model: rule types, next-fire math, outcome resolution, presets.
//! No Rune types here — everything is testable with injected time/offset.

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use time::{Duration as TDuration, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Local UTC offset right now; falls back to UTC where the platform refuses.
pub fn local_offset() -> UtcOffset {
    OffsetDateTime::now_local().map(|d| d.offset()).unwrap_or(UtcOffset::UTC)
}

fn to_local(secs: i64, off: UtcOffset) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(secs)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
        .to_offset(off)
}

/// "HH:MM" wall-clock rendering of a unix timestamp in `off`.
pub fn fmt_hm(secs: i64, off: UtcOffset) -> String {
    let d = to_local(secs, off);
    format!("{:02}:{:02}", d.hour(), d.minute())
}

/// Local calendar date (as unix secs at local midnight) of `secs` in `off`.
pub fn local_day_start(secs: i64, off: UtcOffset) -> i64 {
    let d = to_local(secs, off);
    PrimitiveDateTime::new(d.date(), Time::MIDNIGHT)
        .assume_offset(off)
        .unix_timestamp()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Reminder,
    Task,
    Ritual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    At(i64),
    AfterSecs { secs: u32, created: i64 },
    Every { minutes: u32, anchor: i64 },
    DailyAt { hour: u8, minute: u8 },
    /// weekday: 0 = Monday … 6 = Sunday.
    WeeklyAt { weekday: u8, hour: u8, minute: u8 },
}

impl Trigger {
    pub fn is_one_time(&self) -> bool {
        matches!(self, Trigger::At(_) | Trigger::AfterSecs { .. })
    }

    fn at_hm(date: time::Date, hour: u8, minute: u8, off: UtcOffset) -> i64 {
        let t = Time::from_hms(hour % 24, minute % 60, 0).unwrap_or(Time::MIDNIGHT);
        PrimitiveDateTime::new(date, t).assume_offset(off).unix_timestamp()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertStyle {
    OsNotification,
    ToastPopup { auto_hide_secs: u32 },
    ModalClosable,
    ModalBlocking,
    FullscreenBreak { break_secs: u32 },
}

impl AlertStyle {
    /// Foreground surfaces show one at a time and queue; the rest never block.
    pub fn is_foreground(&self) -> bool {
        matches!(self, AlertStyle::ModalClosable | AlertStyle::ModalBlocking | AlertStyle::FullscreenBreak { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionKind {
    Done,
    Snooze,
    Dismiss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Done,
    Dismissed,
    Ignored,
    Skipped,
    /// Recorded when the user snoozes; the occurrence itself stays unresolved.
    Snoozed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AlertRule {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub kind: Kind,
    pub trigger: Trigger,
    pub style: AlertStyle,
    pub actions: Vec<ActionKind>,
    pub snooze_mins: u32,
    pub escalate_after_min: Option<u32>,
    /// Ritual only: instruction shown during the break.
    pub break_text: String,
    pub enabled: bool,
    pub done: bool,
    pub created_at: i64,
    pub next_fire_at: Option<i64>,
}

/// Earliest fire time strictly after `after`, if any.
pub fn next_fire(rule: &AlertRule, after: i64, off: UtcOffset) -> Option<i64> {
    match rule.trigger {
        Trigger::At(t) => (t > after).then_some(t),
        Trigger::AfterSecs { secs, created } => {
            let t = created + i64::from(secs);
            (t > after).then_some(t)
        }
        Trigger::Every { minutes, anchor } => {
            let iv = i64::from(minutes.max(1)) * 60;
            if after < anchor + iv {
                Some(anchor + iv)
            } else {
                let k = (after - anchor) / iv + 1;
                Some(anchor + k * iv)
            }
        }
        Trigger::DailyAt { hour, minute } => {
            let today = to_local(after, off).date();
            let cand = Trigger::at_hm(today, hour, minute, off);
            if cand > after {
                Some(cand)
            } else {
                Some(Trigger::at_hm(today + TDuration::days(1), hour, minute, off))
            }
        }
        Trigger::WeeklyAt { weekday, hour, minute } => {
            let today = to_local(after, off).date();
            let cur = today.weekday().number_from_monday() as i64 - 1; // 0=Mon
            let ahead = (i64::from(weekday % 7) - cur).rem_euclid(7);
            let cand = Trigger::at_hm(today + TDuration::days(ahead), hour, minute, off);
            if cand > after {
                Some(cand)
            } else {
                Some(Trigger::at_hm(today + TDuration::days(ahead + 7), hour, minute, off))
            }
        }
    }
}

/// Recompute `next_fire_at` from `now` (a fire due exactly now counts).
pub fn schedule_next(rule: &mut AlertRule, now: i64, off: UtcOffset) {
    rule.next_fire_at = if rule.enabled {
        next_fire(rule, now.saturating_sub(1), off)
    } else {
        None
    };
}

/// Apply an occurrence outcome per the lifecycle matrix (see spec).
pub fn resolve_outcome(
    rule: &mut AlertRule,
    outcome: Outcome,
    scheduled_fire: i64,
    action_at: i64,
    off: UtcOffset,
) {
    match rule.trigger {
        Trigger::At(_) | Trigger::AfterSecs { .. } => {
            rule.done = outcome == Outcome::Done && rule.kind == Kind::Task;
            rule.enabled = false;
            rule.next_fire_at = None;
        }
        Trigger::DailyAt { .. } | Trigger::WeeklyAt { .. } => {
            rule.done = false;
            // First slot after BOTH the scheduled fire and the action: a rule
            // resolved days late (sleep catch-up) never replays missed slots.
            rule.next_fire_at = next_fire(rule, scheduled_fire.max(action_at), off);
        }
        Trigger::Every { minutes, .. } => {
            let iv = i64::from(minutes.max(1)) * 60;
            rule.done = false;
            match outcome {
                Outcome::Done => {
                    if let Trigger::Every { anchor, .. } = &mut rule.trigger {
                        *anchor = action_at;
                    }
                    rule.next_fire_at = Some(action_at + iv);
                }
                Outcome::Dismissed | Outcome::Ignored | Outcome::Skipped | Outcome::Snoozed => {
                    // Anchor phase preserved, but never a slot in the past:
                    // long-sleep catch-up jumps straight to the next future slot.
                    rule.next_fire_at = next_fire(rule, scheduled_fire.max(action_at), off);
                }
            }
        }
    }
}

pub fn presets(now: i64) -> Vec<AlertRule> {
    let mk = |id: u64, title: &str, kind: Kind, trigger: Trigger, style: AlertStyle,
              actions: Vec<ActionKind>, snooze_mins: u32, break_text: &str, enabled: bool,
              next: i64| AlertRule {
        id,
        title: title.into(),
        body: String::new(),
        kind,
        trigger,
        style,
        actions,
        snooze_mins,
        escalate_after_min: None,
        break_text: break_text.into(),
        enabled,
        done: false,
        created_at: now,
        next_fire_at: Some(next),
    };
    vec![
        mk(1, "20-20-20 eye break", Kind::Ritual,
            Trigger::Every { minutes: 20, anchor: now },
            AlertStyle::FullscreenBreak { break_secs: 20 },
            vec![ActionKind::Done, ActionKind::Snooze], 5,
            "Look at something about 6 metres away.", true, now + 20 * 60),
        mk(2, "Drink water", Kind::Ritual,
            Trigger::Every { minutes: 60, anchor: now },
            AlertStyle::ToastPopup { auto_hide_secs: 8 },
            vec![ActionKind::Done, ActionKind::Dismiss], 10,
            "", true, now + 60 * 60),
        mk(3, "Pomodoro", Kind::Ritual,
            Trigger::Every { minutes: 25, anchor: now },
            AlertStyle::FullscreenBreak { break_secs: 300 },
            vec![ActionKind::Done, ActionKind::Snooze], 5,
            "Take a 5-minute break.", false, now + 25 * 60),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-01-01T00:00:00Z (a Thursday)
    const T0: i64 = 1_767_225_600;

    fn rule(trigger: Trigger) -> AlertRule {
        AlertRule {
            id: 1,
            title: "t".into(),
            body: String::new(),
            kind: Kind::Reminder,
            trigger,
            style: AlertStyle::ModalClosable,
            actions: vec![ActionKind::Done],
            snooze_mins: 10,
            escalate_after_min: None,
            break_text: String::new(),
            enabled: true,
            done: false,
            created_at: T0,
            next_fire_at: None,
        }
    }

    #[test]
    fn at_fires_only_in_the_future() {
        let r = rule(Trigger::At(T0 + 100));
        assert_eq!(next_fire(&r, T0, UtcOffset::UTC), Some(T0 + 100));
        assert_eq!(next_fire(&r, T0 + 100, UtcOffset::UTC), None);
    }

    #[test]
    fn after_secs_is_created_plus_secs() {
        let r = rule(Trigger::AfterSecs { secs: 600, created: T0 });
        assert_eq!(next_fire(&r, T0, UtcOffset::UTC), Some(T0 + 600));
        assert_eq!(next_fire(&r, T0 + 600, UtcOffset::UTC), None);
    }

    #[test]
    fn every_steps_from_anchor() {
        let r = rule(Trigger::Every { minutes: 20, anchor: T0 });
        assert_eq!(next_fire(&r, T0, UtcOffset::UTC), Some(T0 + 1200));
        assert_eq!(next_fire(&r, T0 + 1199, UtcOffset::UTC), Some(T0 + 1200));
        assert_eq!(next_fire(&r, T0 + 1200, UtcOffset::UTC), Some(T0 + 2400));
        assert_eq!(next_fire(&r, T0 + 10_000, UtcOffset::UTC), Some(T0 + 10_800));
    }

    #[test]
    fn daily_rolls_to_tomorrow_once_passed() {
        let r = rule(Trigger::DailyAt { hour: 9, minute: 0 });
        assert_eq!(next_fire(&r, T0, UtcOffset::UTC), Some(T0 + 9 * 3600));
        assert_eq!(next_fire(&r, T0 + 9 * 3600, UtcOffset::UTC), Some(T0 + 86_400 + 9 * 3600));
    }

    #[test]
    fn weekly_finds_next_monday() {
        // T0 is Thursday 2026-01-01; next Monday 09:00 is +4 days.
        let r = rule(Trigger::WeeklyAt { weekday: 0, hour: 9, minute: 0 });
        assert_eq!(next_fire(&r, T0, UtcOffset::UTC), Some(T0 + 4 * 86_400 + 9 * 3600));
        // On Monday itself before the slot: today.
        assert_eq!(next_fire(&r, T0 + 4 * 86_400, UtcOffset::UTC), Some(T0 + 4 * 86_400 + 9 * 3600));
    }

    #[test]
    fn daily_respects_offset() {
        // At UTC+2, local 09:00 is 07:00Z.
        let off = UtcOffset::from_hms(2, 0, 0).unwrap();
        let r = rule(Trigger::DailyAt { hour: 9, minute: 0 });
        assert_eq!(next_fire(&r, T0, off), Some(T0 + 7 * 3600));
    }

    #[test]
    fn one_time_done_disables() {
        let mut r = rule(Trigger::At(T0 + 100));
        r.kind = Kind::Task;
        resolve_outcome(&mut r, Outcome::Done, T0 + 100, T0 + 110, UtcOffset::UTC);
        assert!(!r.enabled);
        assert!(r.done);
        assert_eq!(r.next_fire_at, None);
    }

    #[test]
    fn one_time_dismissed_task_is_skipped_not_done() {
        let mut r = rule(Trigger::At(T0 + 100));
        r.kind = Kind::Task;
        resolve_outcome(&mut r, Outcome::Dismissed, T0 + 100, T0 + 110, UtcOffset::UTC);
        assert!(!r.enabled);
        assert!(!r.done);
    }

    #[test]
    fn daily_task_done_rearms_next_slot() {
        let mut r = rule(Trigger::DailyAt { hour: 9, minute: 0 });
        r.kind = Kind::Task;
        r.done = true;
        let fire = T0 + 9 * 3600;
        resolve_outcome(&mut r, Outcome::Done, fire, fire + 60, UtcOffset::UTC);
        assert!(r.enabled);
        assert!(!r.done);
        assert_eq!(r.next_fire_at, Some(fire + 86_400));
    }

    #[test]
    fn ritual_done_rebases_anchor_to_completion() {
        let mut r = rule(Trigger::Every { minutes: 20, anchor: T0 });
        r.kind = Kind::Ritual;
        resolve_outcome(&mut r, Outcome::Done, T0 + 1200, T0 + 1300, UtcOffset::UTC);
        assert_eq!(r.next_fire_at, Some(T0 + 1300 + 1200));
    }

    #[test]
    fn ritual_ignored_preserves_cadence() {
        let mut r = rule(Trigger::Every { minutes: 20, anchor: T0 });
        r.kind = Kind::Ritual;
        resolve_outcome(&mut r, Outcome::Ignored, T0 + 1200, T0 + 1208, UtcOffset::UTC);
        assert_eq!(r.next_fire_at, Some(T0 + 2400));
    }

    #[test]
    fn presets_have_the_promised_shapes() {
        let ps = presets(T0);
        let eye = ps.iter().find(|r| r.title.contains("20-20-20")).expect("eye preset");
        assert_eq!(eye.kind, Kind::Ritual);
        assert_eq!(eye.trigger, Trigger::Every { minutes: 20, anchor: T0 });
        assert_eq!(eye.style, AlertStyle::FullscreenBreak { break_secs: 20 });
        assert!(eye.enabled);
        let pomo = ps.iter().find(|r| r.title.contains("Pomodoro")).expect("pomodoro preset");
        assert_eq!(pomo.style, AlertStyle::FullscreenBreak { break_secs: 300 });
        assert!(!pomo.enabled);
    }

    #[test]
    fn schedule_next_includes_due_now() {
        let mut r = rule(Trigger::DailyAt { hour: 0, minute: 0 });
        schedule_next(&mut r, T0, UtcOffset::UTC);
        assert_eq!(r.next_fire_at, Some(T0));
    }

    #[test]
    fn ritual_ignored_after_long_sleep_jumps_to_future_slot() {
        let mut r = rule(Trigger::Every { minutes: 20, anchor: T0 });
        r.kind = Kind::Ritual;
        let action = T0 + 260_400; // ~3 days after the scheduled slot
        resolve_outcome(&mut r, Outcome::Ignored, T0 + 1200, action, UtcOffset::UTC);
        assert_eq!(r.next_fire_at, Some(T0 + 261_600));
        assert!(r.next_fire_at.unwrap() > action);
    }

    #[test]
    fn daily_ignored_after_long_sleep_jumps_to_future_slot() {
        let mut r = rule(Trigger::DailyAt { hour: 9, minute: 0 });
        r.kind = Kind::Task;
        let scheduled = T0 + 9 * 3600;
        let action = T0 + 3 * 86_400 + 10 * 3600; // day 4, 10:00
        resolve_outcome(&mut r, Outcome::Ignored, scheduled, action, UtcOffset::UTC);
        assert_eq!(r.next_fire_at, Some(T0 + 4 * 86_400 + 9 * 3600));
    }
}

//! One JSON file: rules + settings + capped history. Written only on change,
//! atomically (temp sibling + rename). Corrupt file → `.bak` kept, presets loaded.

use crate::model::{AlertRule, Outcome, now_unix, presets};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};

pub const HISTORY_CAP: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CatchUp {
    /// Overdue rules fire once on wake/resume (default).
    FireOnceOnWake,
    /// Rituals skip missed cycles silently; one-time rules still fire once.
    SkipMissedRituals,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub launch_at_login: bool,
    pub catch_up: CatchUp,
    pub default_snooze_mins: u32,
    pub hard_cap_min: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            launch_at_login: false,
            catch_up: CatchUp::FireOnceOnWake,
            default_snooze_mins: 10,
            hard_cap_min: 10,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEvent {
    pub rule_id: u64,
    pub title: String,
    pub outcome: Outcome,
    pub at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Store {
    pub rules: Vec<AlertRule>,
    pub settings: Settings,
    #[serde(default)]
    pub history: VecDeque<HistoryEvent>,
    pub next_id: u64,
}

impl Store {
    pub fn default_with_presets(now: i64) -> Self {
        Store {
            rules: presets(now),
            settings: Settings::default(),
            history: VecDeque::new(),
            next_id: 4,
        }
    }

    pub fn load(path: &Path) -> Store {
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Store>(&text) {
                Ok(mut s) => {
                    s.history.truncate_front_overflow();
                    s
                }
                Err(_) => {
                    let mut bak = path.as_os_str().to_os_string();
                    bak.push(".bak");
                    let _ = std::fs::rename(path, PathBuf::from(bak));
                    Store::default_with_presets(now_unix())
                }
            },
            Err(_) => Store::default_with_presets(now_unix()),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut tmp = path.as_os_str().to_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        let text = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    pub fn record(&mut self, ev: HistoryEvent) {
        self.history.push_back(ev);
        self.history.truncate_front_overflow();
    }
}

trait TruncateOverflow {
    fn truncate_front_overflow(&mut self);
}

impl TruncateOverflow for VecDeque<HistoryEvent> {
    fn truncate_front_overflow(&mut self) {
        while self.len() > HISTORY_CAP {
            self.pop_front();
        }
    }
}

/// `$XDG_CONFIG_HOME/kairos/store.json`, else `~/.config/kairos/store.json`.
/// Migrates a pre-rename `taskhub` store forward on first use.
pub fn app_data_file() -> PathBuf {
    let new = kairos_path();
    migrate_legacy(&new);
    new
}

fn kairos_path() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_CONFIG_HOME") {
        if !x.is_empty() {
            return PathBuf::from(x).join("kairos").join("store.json");
        }
    }
    if let Ok(h) = std::env::var("HOME") {
        if !h.is_empty() {
            return PathBuf::from(h).join(".config").join("kairos").join("store.json");
        }
    }
    std::env::temp_dir().join("kairos").join("store.json")
}

fn migrate_legacy(new: &Path) {
    if new.exists() {
        return;
    }
    let Some(grand) = new.parent().and_then(|p| p.parent()) else { return };
    let old = grand.join("taskhub").join("store.json");
    if old.exists() {
        if let Some(parent) = new.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::rename(&old, new);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Outcome;
    use std::path::PathBuf;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("taskhub-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d.join("store.json")
    }

    #[test]
    fn round_trip_preserves_rules_and_settings() {
        let p = tmp("roundtrip");
        let _ = std::fs::remove_file(&p);
        let mut s = Store::default_with_presets(1_700_000_000);
        s.settings.default_snooze_mins = 15;
        s.rules[0].title = "Custom".into();
        s.save(&p).unwrap();
        let back = Store::load(&p);
        assert_eq!(back.rules.len(), 3);
        assert_eq!(back.rules[0].title, "Custom");
        assert_eq!(back.settings.default_snooze_mins, 15);
        assert_eq!(back.next_id, 4);
    }

    #[test]
    fn missing_file_loads_presets() {
        let p = tmp("missing");
        let _ = std::fs::remove_file(&p);
        let s = Store::load(&p);
        assert_eq!(s.rules.len(), 3);
    }

    #[test]
    fn corrupt_file_is_backed_up_and_presets_loaded() {
        let p = tmp("corrupt");
        std::fs::write(&p, "{not json").unwrap();
        let s = Store::load(&p);
        assert_eq!(s.rules.len(), 3);
        let bak = p.with_extension("json.bak").to_string_lossy().replace(".json.bak", ".json.bak");
        let bak_path = {
            let mut os = p.clone().into_os_string();
            os.push(".bak");
            PathBuf::from(os)
        };
        let _ = bak;
        assert!(bak_path.exists(), "backup should exist at {bak_path:?}");
    }

    #[test]
    fn history_is_capped_at_500() {
        let mut s = Store::default_with_presets(0);
        for i in 0..600 {
            s.record(HistoryEvent { rule_id: 1, title: "t".into(), outcome: Outcome::Done, at: i });
        }
        assert_eq!(s.history.len(), 500);
        assert_eq!(s.history.front().unwrap().at, 100);
        assert_eq!(s.history.back().unwrap().at, 599);
    }
}

//! Application state shared across windows. Pure data + handles; all
//! transitions live in `alert::tick` / `alert::resolve_*` (UI-independent).

use crate::alert::{ActiveAlert, ActiveToast, PendingFire, SnoozeTimer, TickFx, Unresolved};
use crate::model::{ActionKind, AlertRule};
use crate::scheduler::SchedShared;
use crate::store::Store;
use crate::ui_editor::Draft;
use rune::{AppHandle, OverlayHandle, Tray, WindowHandle};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Rules,
    History,
    Settings,
}

/// State of the single reusable toast overlay window.
pub struct ToastState {
    pub app: Option<AppHandle<TaskHub>>,
    pub occ: u64,
    pub title: String,
    pub body: String,
    pub actions: Vec<ActionKind>,
    pub snooze_mins: u32,
}

pub struct TaskHub {
    pub store: Store,
    pub store_path: PathBuf,
    pub sched: Arc<SchedShared>,
    pub paused: bool,
    pub queue: VecDeque<PendingFire>,
    pub foreground: Option<ActiveAlert>,
    pub toasts: Vec<ActiveToast>,
    /// OS notifications and hidden toasts awaiting grace resolution/escalation.
    pub unresolved: Vec<Unresolved>,
    pub snooze_timers: Vec<SnoozeTimer>,
    pub next_occ: u64,
    /// Side-effect requests for the next `apply_fx` (drained by poll).
    pub fx: TickFx,
    /// Store changed since last save.
    pub dirty: bool,
    pub alert_window_open: bool,
    /// Post real OS notifications (off in tests/headless scenes unless set).
    pub notify_enabled: bool,
    pub app_handle: Option<AppHandle<TaskHub>>,
    pub toast_handle: Option<OverlayHandle<ToastState>>,
    pub toast_occ_shown: Option<u64>,
    pub alert_handle: Option<WindowHandle>,
    pub tray_slot: Option<Arc<Mutex<Option<Tray>>>>,
    pub tab: Tab,
    /// Editor draft (not persisted).
    pub draft: Option<Draft>,
    /// Unix time of last successful save (for the transient "Saved" hint).
    pub last_saved: Option<i64>,
}

impl TaskHub {
    pub fn new(store: Store, store_path: PathBuf) -> Self {
        TaskHub {
            store,
            store_path,
            sched: SchedShared::new(),
            paused: false,
            queue: VecDeque::new(),
            foreground: None,
            toasts: Vec::new(),
            unresolved: Vec::new(),
            snooze_timers: Vec::new(),
            next_occ: 1,
            fx: TickFx { tray_dirty: true, ..Default::default() },
            dirty: false,
            alert_window_open: false,
            notify_enabled: false,
            app_handle: None,
            toast_handle: None,
            toast_occ_shown: None,
            alert_handle: None,
            tray_slot: None,
            tab: Tab::default(),
            draft: None,
            last_saved: None,
        }
    }

    pub fn rule(&self, id: u64) -> Option<&AlertRule> {
        self.store.rules.iter().find(|r| r.id == id)
    }

    pub fn rule_mut(&mut self, id: u64) -> Option<&mut AlertRule> {
        self.store.rules.iter_mut().find(|r| r.id == id)
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        self.fx.tray_dirty = true;
    }
}

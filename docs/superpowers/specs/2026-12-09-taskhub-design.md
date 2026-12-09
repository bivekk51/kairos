# TaskHub — Design

Date: 2026-12-09 · Status: awaiting human approval · Approach: **B (tray-resident desktop app)**

## Intent

A personal, flexible reminder maker for the author's own desktop. One app must cover three
shapes of nudge without three separate tools:

- a **reminder** ("call X at 15:00"),
- a **task** ("finish report, due 15:00, alert me and let me check it off"), and
- an **interval ritual** ("every 20 min, take a 20 s break and look at something ~6 m away" —
  the 20-20-20 eye rule; Pomodoro-style loops are the same shape).

What makes it different from a generic alarm app: the **alert surface is itself configurable
per rule** — a quiet OS notification, a small corner popup, a closable modal, a blocking
(unclosable-until-you-act) modal, or a full-screen break overlay — optionally escalating
from gentle to blocking if ignored.

Built on Rune (`anomalyco/rune`), dark-themed like its settings demo. Primary platform:
Linux desktop; macOS/Windows are best-effort via Rune's cross-platform hosts, verified only
where cheap.

## Goals

1. Create/edit/delete/enable-disable rules of all three shapes from one clean editor.
2. Fire each rule on its trigger, through the alert surface the user picked.
3. Blocking alerts can only be dismissed by an explicit action (Done / Snooze) — no Esc,
   no backdrop click — but can **never lock the user out** (see safety cap below).
4. Survive as a tray-resident background app: closing the window does not quit it;
   launch-at-login optional.
5. Stay lean: essentially zero CPU at rest, no polling loops, on-demand alert windows,
   one small persistence file, minimal dependencies beyond Rune.
6. Verify UI headlessly (Rune `--snap` / `--tree` / `--script`) instead of eyeballing.

## Non-goals (v1)

- Web/mobile builds (a closed browser tab cannot remind anyone).
- Cloud sync, accounts, sharing, calendars/contacts integration.
- Sound packs / custom audio (alerts are visual; OS notification sound comes free where the
  OS provides it).
- OS-level screen locking or focus-grabbing outside the app's own windows.
- Firing while the app is quit or the machine is off/asleep (see catch-up policy).

## Anti-goals

- A modal the user physically cannot escape. Blocking means "no accidental dismiss", never
  "trapped": Done/Snooze always work, and a blocking alert auto-snoozes after a hard cap
  (default 10 min, configurable) back down to a toast/OS notification.
- Busy-waiting, per-second tick loops, or a resident webview/daemon service.
- A settings-maze UI. The editor shows only fields relevant to the chosen shape/style.

## Constraints (from Rune, verified in its docs/examples)

- Rune is pre-release: pin a `dev` git rev and copy the full `[patch.crates-io]` block into
  the workspace root at the same rev. Bump procedure is Rune's documented one.
- Timers fire only while the process runs. v1 therefore runs tray-resident
  (`App::windowless` / `keep_running`, `App::tray`, `rune::login_item`).
- OS notifications via `rune-notify` (immediate fire; it lives outside Rune's default
  workspace members, so its API/pin must be confirmed in a spike step before committing to it).
- Overlays are non-activating always-on-top surfaces (`App::overlay`, `examples/overlay`) —
  good for popups, incapable of forcing interaction. Blocking modals therefore live in a
  normal (secondary) window or an in-window modal layer with focus trapped (`modal_scope`),
  not in an overlay.
- Rune's built-in routing dismisses an active modal on Esc, so a *blocking* surface must be
  built so Esc does not reach that path (plain layer + inert background, or an
  `on_escape` consumer) — behavior to be proven by a headless script test, not assumed.
- Wayland: no global always-on-top guarantees for regular windows; overlays use
  layer-shell where available. Accept platform variance; never promise focus theft.

## Approaches considered

- **A. Single window only.** Toasts/modals inside the main window. Simplest, but alerts hide
  behind other apps — defeats the purpose of a reminder. Rejected.
- **B. Tray-resident (chosen).** Main window is only for managing rules. A scheduler service
  fires alerts onto per-rule surfaces: OS notification, on-demand overlay popup, closable
  modal window/layer, blocking modal, full-screen break overlay. Matches the purpose;
  Rune already ships every primitive (tray, overlay, notify, login item, machine).
- **C. Web/WASM build.** Loses tray, background firing, and OS notifications when the tab
  closes. Rejected.

## Core model (the modularity)

One rule type; shapes are presets that fill it in. No per-shape code paths in the scheduler
or dispatcher.

```text
AlertRule {
  id, title, body,
  kind:     Reminder | Task | Ritual        (preset + UI grouping only)
  trigger:  At(DateTime) | After(minutes) | Every { minutes, anchor }
            | DailyAt(HH:MM) | WeeklyAt { day, HH:MM }
  style:    OsNotification
            | ToastPopup { auto_hide_secs = 8 }
            | ModalClosable
            | ModalBlocking
            | FullscreenBreak { break_secs }   // break length lives here, never duplicated
  actions:  subset of { Done, Snooze(minutes), Dismiss }   (ModalBlocking excludes Dismiss)
  escalate_after_min: Option<u32>           (gentle style → ModalBlocking if ignored)
  ritual:   Option<RitualCfg>               (Ritual only: break_text; period = Trigger::Every)
  enabled:  bool,
  task:     Option<TaskCfg>                 (Task only: due follows trigger; done state)
  created_at, last_fired_at, next_fire_at   (next_fire_at is cached, recomputed on change)
}
```

- Rituals loop: on Done they reschedule at `Every` from completion time (a simple,
  predictable anchor; skipped occurrences during sleep are not replayed one-by-one).
- Tasks: Done marks the occurrence complete (one-time tasks then disable; daily/weekly
  tasks roll to their next slot). Full outcome matrix below.
- Presets shipped: `20-20-20` (Every 20 min, `FullscreenBreak { 20 }`, text "Look at
  something ~6 m away"), `Pomodoro` (Every 25 min, `FullscreenBreak { 300 }`), `Hydrate`
  (Every 60 min, toast) — presets are just prefilled `AlertRule`s the user can edit into
  anything. Editor restricts kind×trigger to: Reminder/Task ∈ {At, After, DailyAt,
  WeeklyAt}; Ritual ∈ {Every} only. (A repeating "task" is Daily/Weekly; a looping
  nudge is a Ritual.)

### Lifecycle semantics (settled in builder check, 2026-12-09)

One *occurrence* of a rule resolves exactly once, as `Done | Snoozed | Dismissed |
Ignored | Skipped` (recorded in history). Snooze does not resolve: it refires the same
occurrence after `snooze_mins` **measured from the press**, repeatable without limit,
each time rebasing that occurrence's "scheduled fire" to the snoozed fire time.

| Rule | Done | Dismiss / Ignored | Snooze, then Done/Dismiss |
|---|---|---|---|
| Reminder/Task, one-time (At/After) | disabled (Task: completed) | disabled (Task: skipped, not done) | refire; eventual Done/Dismiss disables |
| Reminder/Task, Daily/Weekly | next wall-clock slot, stays enabled (Task done-flag resets) | next wall-clock slot, stays enabled | refire; then next wall-clock slot |
| Ritual (Every) | next = completion + Every (anchor rebases) | next = scheduled fire + Every (anchor preserved; ignoring never drifts cadence) | Done rebases to that completion; Dismiss/Ignored resumes from snoozed fire + Every |

- **Save/re-enable with a past time:** one-time `At` in the past fires immediately once
  (explicit user act); Daily/Weekly roll to the next future slot; re-enabling a completed
  one-time Task clears `done` and follows the one-time rule; re-enabling a Ritual rebases
  anchor to now. No path emits a burst.
- **Ignored** = the surface timed out with no action. Toast: at auto-hide. OsNotification:
  at `escalate_after` if set, else after a fixed 60 s visibility grace. Closable modal:
  only via escalation (below) — left open, it stays open. FullscreenBreak expiry counts
  as **Done** (the break was taken), never Ignored.
- **Escalation (once per occurrence):** starts at fire time; only surfaces that can be
  ignored (Toast, OsNotification, Closable) escalate — the original surface is closed and
  *replaced* by ModalBlocking as the same occurrence. After a blocking alert auto-snoozes
  at the hard cap, it refires blocking once after the snooze interval; a second hard-cap
  expiry resolves the occurrence as `Skipped`. Alerts can never loop indefinitely.
- **Ritual timing:** `Every.minutes` is the sole period control, measured completion →
  next break start (break time belongs to the past cycle). Pomodoro = Every 25 min +
  5 min break ⇒ ~30 min start-to-start when completed at break end; delays shift the
  cadence by design (no anchor fights). A non-Ritual with FullscreenBreak takes its
  duration from the style's `break_secs`; the editor shows that field whenever
  FullscreenBreak is picked, whatever the kind.

### Overlap & queueing

- Foreground surfaces (ModalClosable, ModalBlocking, FullscreenBreak) show **one at a
  time**; additional foreground firings queue. Dequeue priority: escalated Blocking first,
  then Blocking/FullscreenBreak, then Closable; FIFO within a class. Nothing preempts a
  visible foreground surface. A firing whose rule is already queued coalesces (dropped).
- Toast/OsNotification never queue and never block: toasts stack (max 3, oldest dropped),
  OS notifications fire immediately, even while a modal is up.
- Escalation timers run on *shown* time for foreground surfaces, *fire* time for
  Toast/OsNotification. A queued alert's escalation clock starts when it becomes visible.

### Pause all (tray)

Session-only (never persisted; restart starts unpaused — a forgotten pause must not
silently disable reminders for days). While paused the scheduler sleeps with no
deadlines and unshown queued alerts are held. Already-visible alerts and their
escalation/hard-cap timers are unaffected. On resume, normal catch-up applies: each
due rule fires at most once.

### OsNotification fallback (if actions are undetectable)

Expected case, planned for: OsNotification is fire-and-forget. Done/Snooze/Dismiss are
disabled for that style in the editor (with a one-line note); the occurrence resolves
`Ignored` after the grace/escalation window above, and a Task on this style is checked
off from the main window list instead. The style itself is retained; nothing degrades
to ToastPopup silently.

### Scheduler

- A long-lived service (`rune::task::serve`) owns timing. It sleeps on a condition variable
  until the nearest deadline or a "rules changed" signal — **no periodic ticking**.
- On wake it emits due alerts to the UI thread (`Waker` → `poll`) and recomputes the next
  deadline. UI `poll` returns `false` (zero work) whenever nothing changed.
- Catch-up policy after sleep/quit-gap: `Ritual` fires **once** immediately if overdue
  (then resumes cadence); one-time `Reminder`/`Task` fire immediately and are marked
  overdue; nothing replays a backlog. Global setting: `FireOnceOnWake` (default) or
  `SkipMissedRituals`.
- Countdowns in the main window update at 1 Hz **only while that window is visible**
  (Rune wake deadlines), never in tray-only mode.

### Alert dispatch & escalation

A pure state machine (`rune::machine`) per firing: `Shown(style) → [timer] → Escalated |
Done | Snoozed | Dismissed`, fenced by an `Attempt` token so stale timers can't act twice.
Surfaces:

| Style | Surface | Dismissal |
|---|---|---|
| OsNotification | `rune-notify` toast | OS handles; action buttons where supported |
| ToastPopup | On-demand overlay card, corner of primary display, auto-hide (default 8 s) | click / timeout |
| ModalClosable | Modal layer/window over main window | Esc, backdrop click, Done |
| ModalBlocking | Layer/window, inert background, spring-in card | Done/Snooze only; auto-snooze at hard cap |
| FullscreenBreak | Full-screen dim overlay/window, countdown ring, break text | auto after break_secs; Done/Snooze anytime |

Alert windows/overlays are **created on fire and destroyed on dismiss** — nothing permanent
is kept on screen, and no extra window holds resources at rest.

### Persistence

- One JSON file in the platform app-data dir (`rules.json`): rules + settings + capped
  history (last 500 events, ring). Loaded at startup; written **only when something
  changes** (atomic write via temp-file + rename), never per tick.
- Corrupt/missing file → start empty with defaults, keep a `.bak` of the unreadable file.

## UI (dark, Rune settings-demo aesthetic)

Main window (~760×540), `tok::Theme` dark tokens, spring motion, `rune-kit` controls where
they fit (switches, sliders, segmented picker, text fields):

- **Header:** "TaskHub", next-fire readout ("Next up 18:42"), `[+ New]`.
- **Left column — rules list** (virtualized): one row per rule — icon dot by kind, title,
  trigger summary ("Every 20 min", "Today 15:00"), style chip ("Toast", "Blocking"),
  enable switch, overdue/done state.
- **Right column — detail/editor:** title & note fields; kind segmented control
  (Reminder/Task/Ritual); trigger controls that morph per kind (datetime, in-minutes,
  interval+anchor, daily/weekly); alert-style picker with one-line consequence text;
  action toggles (Done/Snooze mins/Dismiss) that disable illegal combos (no Dismiss on
  Blocking); escalation toggle ("→ Blocking if ignored after __ min"); break-text field
  shown only for Ritual, break-length field whenever FullscreenBreak is picked.
  `[Save] [Delete]`.
- **Views/tabs:** `Rules` (above), `History` (fired/done/snoozed log, newest first),
  `Settings` (launch-at-login switch, catch-up policy, default snooze, hard cap, theme).
- **Tray menu:** Open TaskHub · Pause all · next-fire label · Quit. (Menu + icon only;
  no tray window.)
- **Blocking alert:** dimmed backdrop blur, centered card, big title/body, spring entrance,
  buttons only — no close affordance anywhere.
- **Break overlay:** full-screen dim, large countdown ring + seconds, break instruction
  text, quiet styling (it's an eye rest — nothing flashes).

## Lean budget (hard requirements, not aspirations)

- Idle CPU ≈ 0%: scheduler blocks on condvar; `poll` is false at rest; nothing ticks while
  hidden. (Rune already releases window resources after 10 s idle.)
- Tray-only mode holds no window at all; alert surfaces are transient.
- Dependencies beyond Rune: `serde`/`serde_json` (persistence) and `time` (local dates/DST)
  only. No async runtime, no database, no webview. (Builder may swap `time` for Rune-core
  clock utilities if they cover local time — fewer deps wins.)
- Release profile: `strip = true`, thin LTO optional; verify with Rune's `app-audit` script.
- Rule list uses `virtual_rows`; unchanged subtrees memoized. History capped.

## File layout (single crate, clean seams)

```text
Cargo.toml                  # pinned rune rev + patch block, lean release profile
src/main.rs                 # App wiring: window, tray, overlay spec, login item
src/model.rs                # AlertRule, Trigger, AlertStyle, presets (pure data + next-fire math)
src/store.rs                # JSON load/save (atomic), settings, history ring
src/scheduler.rs            # task::serve service: condvar sleep, due emission, catch-up
src/alert.rs                # dispatch: notify/overlay/modal/break + escalation machine
src/ui/mod.rs               # root view: header, tabs, columns
src/ui/rule_list.rs         # virtualized rows
src/ui/editor.rs            # create/edit form, per-kind/style field morphing
src/ui/history.rs  src/ui/settings.rs
src/ui/surfaces.rs          # toast card, blocking modal, break overlay views
tests/                      # headless: next-fire math, store round-trip, scripted fire→alert flows
```

## Verification (per Rune tooling)

- Unit tests: next-fire computation for every trigger (incl. DST edges, overdue catch-up),
  store round-trip, reminder/task/ritual preset equivalence.
- Headless scripted runs (`--script` + `--snap`/`--tree`): create each style, fire it,
  assert the right surface is in the tree; assert blocking surface ignores Esc and backdrop
  press, and Done/Snooze dismisses; assert break overlay counts down and auto-dismisses.
- Lean check: `scripts/app-audit`, plus a manual idle observation (no periodic wakes).

## Spike step 0 (before building on assumptions)

Clone Rune at the pinned rev; confirm (a) `rune-notify` API + whether it can be depended on
at that rev, (b) the minimal blocking-layer recipe that defeats Esc-dismissal, (c) overlay
placement on Linux/Wayland. If (a) fails, `OsNotification` degrades to `ToastPopup` for v1
— the model does not change.

## Left to the builder

- Exact rev pin and any patch-list drift at pin time.
- `time` vs Rune-core clock for local time; icon glyphs; precise dark tokens (reuse Rune's
  OpenCode theme first).
- Whether escalation timers reuse the scheduler service or the UI wake deadline (pick the
  one keeping tray-only mode timer-complete).

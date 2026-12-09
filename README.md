# TaskHub

A lean, tray-resident reminder maker for the desktop, built on [Rune](https://github.com/anomalyco/rune) with its `rune-kit` components and OpenCode theme.

![TaskHub main window: rule list and editor](docs/screenshots/main.png)

One app for three shapes of nudge — a one-time **Reminder**, a checkable **Task**, and a looping **Ritual** — each with its own trigger and its own way of interrupting you. Create a rule, pick how it should get your attention (with a live **Preview**), and close the window: TaskHub keeps running in the tray and fires on schedule.

Ships with three presets: **20-20-20 eye break** (every 20 min → full-screen 20-second break), **Drink water** (hourly popup), and **Pomodoro** (25 min work + 5 min break, off by default). Every preset is just a prefilled rule — edit it into anything.

## Alert surfaces

| Surface | What happens |
|---|---|
| **OS notification** | System banner (`rune-notify`). Fire-and-forget — no Done/Snooze buttons, since the OS can't report them back. |
| **Popup** | Small always-on-top corner card that fades away on its own. Done / Snooze / Dismiss. |
| **Modal** | Card over a dimmed backdrop. Esc, backdrop click, or × dismisses it. |
| **Blocking** | Blocks the screen until you finish: no Esc, no ×, no backdrop dismiss — Done/Snooze only, with a hard-cap auto-snooze (default 10 min) so it can never trap you. |
| **Full-screen break** | Quiet full-screen countdown with your break instruction, for eye-rest rituals. |

![Blocking alert](docs/screenshots/blocking.png)

![Popup toast](docs/screenshots/toast.png)

Any gentle surface can **escalate to Blocking** if ignored for N minutes. Foreground alerts queue one at a time (blocking first); popups and OS notifications never block anything.

![Full-screen break](docs/screenshots/break.png)

## Quick start

```sh
cargo build --release
./target/release/taskhub            # windowed; close it and it lives in the tray
./target/release/taskhub --background   # tray-only from the start
```

Linux needs Rune's runtime libraries (`libxkbcommon`, `libwayland-client` — e.g. `pacman -S libxkbcommon wayland` on Arch, `apt-get install libxkbcommon0 libwayland-client0` on Debian/Ubuntu).

**Make your first rule:** `+ New rule` → pick a kind and an alert surface (cards show a mini illustration of each) → set when it should fire ("In [1] minutes", "Every [20] minutes", "Daily at [09:00]"…) → **Preview** to see the interruption → **Save**.

**Tray menu:** Open TaskHub · what's next · Pause all · Quit. Closing the window never quits the app; quit from the tray or with Ctrl/Cmd+Q. **Settings** (in the sidebar) holds launch-at-login, pause-all, missed-alert behaviour, and snooze/hard-cap timings.

## How it works

- **One rule model.** Reminder, Task, and Ritual are presets over a single `AlertRule`: a trigger (`At`, `After`, `Every`, `DailyAt`, `WeeklyAt`), an alert surface, actions (Done / Snooze / Dismiss), and optional escalation. The scheduler and dispatcher never branch on kind.
- **Lean scheduler.** A single thread sleeps on a condvar until the nearest deadline, then wakes the UI once. No tick loops, no polling. Measured: **0 CPU ticks over 5 s at steady state** with the window open, and Rune's `app-audit` script reports no findings on this repo.
- **On-demand surfaces.** Alert windows and toasts are created when they fire and destroyed when dismissed; tray-only mode holds no window at all.
- **One file of state.** Rules, settings, and a capped history (500 events) live in `~/.config/taskhub/store.json` (or `$XDG_CONFIG_HOME/taskhub/store.json`), written atomically and only when something changes.
- **Missed alerts.** After sleep or pause, overdue rules fire **once** on wake (default) — or missed ritual cycles are skipped silently (Settings → *Missed alerts*). Nothing replays a backlog.
- **Dependencies** beyond Rune: `rune-kit`, `rune-theme-opencode` (same pinned rev), `serde`/`serde_json`, `time`. No async runtime, no database, no webview. Release binary is stripped.

Architecture (single crate, ~3.4k lines):

| File | Owns |
|---|---|
| `src/model.rs` | Rule types, next-fire math, lifecycle outcomes, presets (pure, no Rune) |
| `src/store.rs` | JSON persistence (atomic saves, capped history, corrupt-file recovery) |
| `src/scheduler.rs` | Condvar timer thread that wakes the UI at deadlines |
| `src/alert.rs` | Firing, queueing, escalation, snooze, hard-cap state machine |
| `src/ui.rs` / `src/ui_editor.rs` | Main window (sidebar, list, grouped editor) on rune-kit |
| `src/ui_surfaces.rs` | Blocking/modal/break window, toast overlay, OS notifications, poll glue |
| `src/state.rs` | Shared app state |

## Caveats

- Timers fire only while the app is running — that's the tray-resident design; quit the app and nothing fires until relaunch (launch-at-login helps).
- "Blocking" is in-app only: it ignores Esc/×/backdrop, but cannot OS-lock your screen.
- Rune is pre-release. This project pins rev `6a7cb4fadafb212e16aca94369f8abea8066b036` with the matching `[patch.crates-io]` block in `Cargo.toml`. To bump: update every `rev`, check Rune's root `Cargo.toml` at the new rev for patch-list drift, rebuild.
- Primary platform is Linux; macOS/Windows work through Rune's cross-platform hosts but are less exercised.

## Development

```sh
cargo test                                   # 49 tests: model math, store, scheduler, alert engine, UI wiring
cargo build                                  # debug
cargo build --release                        # release (headless --snap is debug-only in Rune)
./target/debug/taskhub --list-scenes         # main editor history settings blocking break toast
./target/debug/taskhub --snap /tmp/main.png --scene main --scale 2
./target/debug/taskhub --window alert --snap /tmp/blocking.png --scene blocking
./target/debug/taskhub --window taskhub-toast --snap /tmp/toast.png --scene toast
```

Design docs live in [`docs/superpowers/specs/`](docs/superpowers/specs/) (original design, UI v2 kit redesign); the implementation plan is in [`docs/superpowers/plans/`](docs/superpowers/plans/). Screenshots in this README are headless renders of the real app (`--snap`, scale 2).

MIT · Built on [Rune](https://github.com/anomalyco/rune) (MIT, © Anomaly).

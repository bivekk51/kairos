# TaskHub

A lean, tray-resident reminder maker for the desktop, built on [Rune](https://github.com/anomalyco/rune).

One app for three shapes of nudge:

- **Reminders** — one-time at a time, after an interval, daily, or weekly.
- **Tasks** — same triggers, checkable from the list, with Done/Snooze/Dismiss outcomes.
- **Interval rituals** — a repeating loop with a break: the **20-20-20 eye rule**
  (every 20 min, look at something ~6 m away for 20 s) ships as a preset, alongside
  Pomodoro (25 min + 5 min break) and an hourly water toast. Any preset is just a
  prefilled rule you can edit into anything.

## Alert surfaces (per rule, your pick)

| Surface | Behaviour |
|---|---|
| **OS notif** | Real system notification (`rune-notify`), fire-and-forget |
| **Popup** | Small always-on-top corner card, auto-hides (8 s), Done/Snooze/Dismiss |
| **Modal** | Card over a dimmed backdrop; Esc / backdrop / × dismisses |
| **Blocking** | No Esc, no ×, no backdrop dismiss — Done/Snooze only, with a hard-cap auto-snooze (default 10 min) so it can never trap you |
| **Break** | Full-screen quiet countdown with your break instruction; expiry counts as Done |

Any gentle surface can **escalate** to Blocking if ignored for N minutes (once per
occurrence). Foreground alerts queue one-at-a-time; toasts and OS notifications never block.

## Lean by construction

- The scheduler is one thread blocked on a condvar until the earliest deadline — no tick
  loops, no polling. Measured on the dev build: **0 CPU ticks over 5 s at steady state**
  with the window open (startup/GPU init excluded), and Rune's own
  `scripts/app-audit` reports no findings on this repo.
- Tray-resident: closing the window keeps the app running in the system tray
  (Open / Pause all / Next-up / Quit); `--background` starts tray-only.
- Alert windows are created on fire and destroyed on dismiss; tray-only mode holds no window.
- One JSON file (`~/.config/taskhub/store.json`, or `$XDG_CONFIG_HOME/taskhub/`), written
  only when something changes; history capped at 500 events.
- Dependencies beyond Rune: `serde`/`serde_json`, `time` only. Release profile strips symbols.

## Run

```sh
cargo run --release          # windowed; close it and it lives in the tray
cargo run --release -- --background   # tray-only from the start
```

Launch-at-login is a toggle in Settings (starts with `--background`).
Quit via the tray menu or Ctrl/Cmd+Q.

## Caveats (honest ones)

- Timers fire only while the app is running — that's the tray-resident design.
  Missed-while-asleep handling: fire once on wake (default) or skip missed ritual
  cycles (Settings → *Skip missed rituals*).
- "Blocking" is in-app only: it ignores Esc/×/backdrop, but cannot OS-lock your screen.
- Rune is pre-release; this project pins Rune `dev` rev
  `6a7cb4fadafb212e16aca94369f8abea8066b036` with the matching `[patch.crates-io]` block
  in `Cargo.toml`. To bump: update every `rev`, check Rune's root `Cargo.toml` at the new
  rev for patch-list drift, rebuild.

## Verify (headless, no display needed)

```sh
cargo test                                    # 37 tests: model math, store, scheduler, engine, UI wiring
./target/debug/taskhub --list-scenes          # main editor history settings blocking break toast
./target/debug/taskhub --snap /tmp/main.png --scene main
./target/debug/taskhub --window alert --snap /tmp/blocking.png --scene blocking
./target/debug/taskhub --window alert --snap /tmp/break.png --scene break
./target/debug/taskhub --window taskhub-toast --snap /tmp/toast.png --scene toast
```

Design: `docs/superpowers/specs/2026-12-09-taskhub-design.md` ·
Plan: `docs/superpowers/plans/2026-12-09-taskhub.md` · MIT.

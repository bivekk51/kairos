# TaskHub UI v2 — Kit Redesign (short design)

Date: 2026-12-09 · Supersedes the hand-rolled UI in `ui.rs`/`ui_editor.rs` (v1, rejected by user as sloppy).

## Intent

Make TaskHub look like Rune's own polished builds (settings demo, OpenCode demo app, kit gallery, www) by using their actual component system instead of imitating it by hand.

## Approaches considered

- **A. Adopt rune-kit + rune-theme-opencode** (chosen). `Button`, `Switch`, `SegmentedControl`, `TextInput`/`Field`, `Badge`, `Progress` with `rune_theme_opencode::kit(cx.system_dark())`. Kit gives focus rings, springs, hover/press states, and metric/radius/typography tokens for free — the exact reasons the demos look finished. Deps: `rune-kit` (default-features=false, as in settings example) + `rune-theme-opencode`, same pinned Rune rev.
- **B. Hand-roll v2 with www tokens** (black + translucent-white surfaces, Geist-style scale). Rejected: v1 already proved hand-rolled controls drift (dead segmented track space, label/field gaps, wrong color space); slower to converge.
- **C. Copy settings-example code wholesale.** Rejected: single-column settings ≠ master/detail reminder app; its hand-rolled segmented/switch are what kit already generalizes.

## Design

- **Palette/type:** kit tokens only (`k.c.*`, `k.ty.*`, `k.radius.*`, `k.metrics`); no raw `Color{..}` literals except kind tints derived from kit accent/success/warning. Dark via theme kit (system scheme).
- **Frame:** sidebar (wordmark, nav rows with kit `Badge` counts, Next-Up card with kit `Progress` at bottom) + content column (pane header, hairline, tab body). Sidebar/main surfaces from kit surface tokens with hairline dividers — no custom purples.
- **Rules list:** dense rows (kit typography): kind chip (tinted rounded square, glyph/letter), title + trigger summary, `Badge` style pill, kit `Switch` (keys `enable-{id}` preserved). Grouped ACTIVE/PAUSED with section labels. Selected row = raised surface.
- **Editor:** sections as grouped rows/labels with kit controls: `Field`+`TextInput` (keys `field-*` preserved), `SegmentedControl` for kind (`kind-*`), surface (`style-*`), trigger (`trig-*`) with `on_pick`, kit `Switch` rows for actions (`act-*`), `Button` Save (`save-rule`)/Cancel/Delete. All Runtime-test keys preserved.
- **Settings/History:** kit switches + segmented catch-up, stepper rows with kit tokens; history rows with `Badge` outcome pills.
- **Surfaces:** toast/modal/break windows restyled with kit tokens + kit `Button`s; behavior unchanged (blocking fences, Esc/close handling, countdown).
- **Root:** `rune_kit::root(body, layer)` if kit requires it for its internal overlays/focus; otherwise plain `build(k)` elements (verify at compile time).
- **Fonts:** register theme-opencode fonts via `AppSpec.fonts` if the theme crate exposes them; else Rune defaults (fallback, note in README if so).

## Non-goals

No behavior/engine changes; no new features. Engine/model/scheduler untouched except view-layer call sites. Test keys and headless scenes preserved; UI Runtime tests must pass unchanged (except window sizes if needed).

## Verification

`cargo test` (48+), headless snaps of main/editor/settings/history/blocking/break/toast inspected, release rebuild + relaunch.

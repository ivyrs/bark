# Hairline Bar Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Restyle Bark's existing bar in Solai's Dusk dark "hairline" look, with per-workspace items and a dithered battery meter.

**Architecture:** A constants-only `theme.rs` holds colours and the font name. A `dither.rs` holds a pure Bayer 8x8 level function (unit-tested) and one GPUI `canvas` element that paints a meter from it. The bar, clock, workspaces and battery views switch to those constants; their formatting logic is split into small pure functions with tests.

**Tech Stack:** Rust 2024, GPUI 0.3.0, jiff, niri-ipc, zbus (UPower) — all already dependencies. No new crates.

**Spec:** `docs/superpowers/specs/2026-12-10-hairline-bar-design.md`

## Global Constraints

- Follow AGENTS.md: `unsafe_code = "forbid"`, no `unwrap()`/`expect()` on runtime paths, compositor and UPower modules stay GPUI-free.
- **Do not commit.** AGENTS.md forbids commits unless Ivy asks; each task ends by showing `git diff --stat` instead.
- Every task finishes green on, run from the repo root:
  `devenv shell -- cargo fmt --check`, `devenv shell -- cargo clippy --all-targets` (no warnings, pedantic on), `devenv shell -- cargo test`.
- Colours are exactly the spec's Dusk dark table; no other colours are introduced except the dither ramp below.
- One accent only (`ACCENT`), square corners, no rounded corners, no smooth gradients.
- Font: `Aporetic Sans Mono` for all bar text. Labels are plain uppercase (GPUI 0.3.0 has no letter-spacing).
- Sizes: bar height 30px, horizontal padding 16px, values 13px, labels 11px.

## Review Focus

1. **Two outputs connected:** niri reports workspaces from every output, so indices repeat (`01 02 01`). Existing behaviour, fixed in piece 2; it must render without panicking. No test; check by reading `workspaces.rs`.
2. **Workspace index ≥ 10:** label is the plain number (`10`, `12`), never truncated — tested in Task 3.
3. **Battery value outside 0–100** (UPower can briefly report odd values): the meter clamps, never panics or indexes out of range — tested in Task 1 (`level` clamps) and Task 4 (`fill` clamps).
4. **Charging is still visible:** the old bar said "Charging"; the hairline bar keeps that by switching the label from `BAT` to `CHG` while charging — tested in Task 4.
5. **No battery / UPower missing:** shows `BAT --` in `MUTED`, never an empty gap — tested in Task 4.

---

### Task 1: Theme constants and Bayer dithering

**Files:**
- Create: `src/theme.rs`
- Create: `src/dither.rs`
- Modify: `src/main.rs` (add `mod theme; mod dither;`)
- Modify: `AGENTS.md` (Current structure: one line each for `theme.rs`, `dither.rs`)

**Interfaces:**
- Produces, in `theme`: `pub const CANVAS, PANEL, RAISED, BORDER, STRONG, TEXT, EMPHASIS, MUTED, ACCENT, HIGHLIGHT, SUPPORT: u32` (hex, use with `gpui::rgb`), values from the spec table (`STRONG = 0x88878a`); `pub const DITHER_RAMP: [u32; 6] = [0x141316, 0x25222d, 0x484359, 0x5a5477, 0xa194d8, 0xe7daff];` `pub const MONO_FONT: &str = "Aporetic Sans Mono";` `pub const BAR_HEIGHT: f32 = 30.0;`
- Produces, in `dither`: `pub fn level(value: f32, x: usize, y: usize, levels: usize) -> usize` and `pub fn meter(fill: f32) -> impl IntoElement`.

- [ ] **Step 1: Write the failing tests in `src/dither.rs`**

```rust
#[test] fn zero_is_bottom_level_everywhere()   // all 8x8 cells: level(0.0, x, y, 6) == 0
#[test] fn one_is_top_level_everywhere()        // all 8x8 cells: level(1.0, x, y, 6) == 5
#[test] fn half_lights_half_the_cells()         // levels = 2: count of level(0.5, x, y, 2) == 1 over 8x8 is 32
#[test] fn never_decreases_as_value_rises()     // for every cell, v in 0..=100 step: level(v/100) is non-decreasing
#[test] fn clamps_out_of_range_values()         // level(-1.0, 3, 5, 6) == 0, level(2.0, 3, 5, 6) == 5
#[test] fn pattern_repeats_every_eight_cells()  // level(0.37, x, y, 6) == level(0.37, x + 8, y + 16, 6)
```

- [ ] **Step 2: Run and see them fail**

Run: `devenv shell -- cargo test dither`
Expected: compile error, `level` not found.

- [ ] **Step 3: Implement `level` and `theme.rs`**

`level`: clamp `value` to 0..=1, `t = value * (levels - 1)`, `i = floor(t)`; return `i + 1` (capped at `levels - 1`) when `frac(t) > (BAYER8[y % 8][x % 8] + 0.5) / 64`, else `i`. `BAYER8` is the standard 8x8 Bayer matrix:

```
 0 32  8 40  2 34 10 42
48 16 56 24 50 18 58 26
12 44  4 36 14 46  6 38
60 28 52 20 62 30 54 22
 3 35 11 43  1 33  9 41
51 19 59 27 49 17 57 25
15 47  7 39 13 45  5 37
63 31 55 23 61 29 53 21
```

- [ ] **Step 4: Run the tests and see them pass**

Run: `devenv shell -- cargo test dither`
Expected: 6 passed.

- [ ] **Step 5: Implement `meter(fill: f32) -> impl IntoElement`**

A `gpui::canvas` sized `w(px(34.)).h(px(8.))` that paints a 17x4 grid of 2px square cells with `window.paint_quad(fill(bounds, rgb(DITHER_RAMP[level])))`. Cell value at column `u = (col + 0.5) / 17`: inside the fill (`u < fill`) it is `0.62 + 0.30 * (u / fill)`, outside it is `0.12`. Clamp `fill` to 0..=1 first. Not unit-tested beyond `level`; checked visually in Task 4.

- [ ] **Step 6: Verify and show the diff**

Run fmt, clippy, test per Global Constraints; then `git diff --stat`.

---

### Task 2: Bar frame and clock

**Files:**
- Modify: `src/main.rs` (`Bar::render`, `open_bar`, `BAR_HEIGHT` moves to `theme`)
- Modify: `src/clock.rs`

**Interfaces:**
- Consumes: `theme::{CANVAS, BORDER, TEXT, EMPHASIS, MUTED, MONO_FONT, BAR_HEIGHT}`.
- Produces: `clock::format_clock(time: &jiff::Zoned) -> (String, String)` returning `(time, date)`.

- [ ] **Step 1: Write the failing test in `src/clock.rs`**

```rust
#[test] fn formats_time_and_uppercase_date() {
    let t: jiff::Zoned = "2026-12-10T18:22:05[UTC]".parse()?;   // test returns Result
    assert_eq!(format_clock(&t), ("18:22".to_owned(), "THU 10 DEC".to_owned()));
}
#[test] fn single_digit_day_has_no_padding() // 2026-12-03 → date "THU 3 DEC"
```

- [ ] **Step 2: Run and see them fail** — `devenv shell -- cargo test clock`; expected: `format_clock` not found.

- [ ] **Step 3: Implement `format_clock`** with jiff `strftime("%H:%M")` and `strftime("%a %-d %b")` then `to_uppercase()`.

- [ ] **Step 4: Run and see them pass** — expected: 2 passed.

- [ ] **Step 5: Restyle**

- `Bar::render`: `bg(rgb(CANVAS))`, `border_b_1()`, `border_color(rgb(BORDER))`, `px(px(16.))`, `font_family(MONO_FONT)`, `text_size(px(13.))`, `text_color(rgb(TEXT))`. Keep the existing three-slot centring.
- `open_bar`: window height and `exclusive_zone` use `theme::BAR_HEIGHT`.
- `Clock::render`: a flex row, `gap(px(10.))`, items centred: time in `EMPHASIS`, date in `MUTED` at `px(11.)`. Timer stays 1s.

- [ ] **Step 6: Verify and show the diff** (as Task 1).

---

### Task 3: Workspace items

**Files:**
- Modify: `src/workspaces.rs`
- Modify: `TODO.md` (tick "Replace the combined text label with one widget per workspace" and "Preserve ordering")

**Interfaces:**
- Consumes: `theme::{ACCENT, TEXT, MUTED}`.
- Produces: `enum Look { Focused, Occupied, Empty }`, `fn look(ws: &Workspace) -> Look`, `fn label(ws: &Workspace) -> String`. Remove `format_workspaces`.

- [ ] **Step 1: Write the failing tests** (build `Workspace` values with a small test helper setting `idx`, `is_focused`, `active_window_id`)

```rust
#[test] fn focused_wins_over_occupied()   // is_focused + Some(window) → Look::Focused
#[test] fn windows_mean_occupied()        // !is_focused + Some(7) → Look::Occupied
#[test] fn no_windows_means_empty()       // !is_focused + None → Look::Empty
#[test] fn labels_are_two_digits()        // idx 3 → "03"; idx 12 → "12"
```

- [ ] **Step 2: Run and see them fail** — `devenv shell -- cargo test workspaces`.

- [ ] **Step 3: Implement `look` and `label`** (`format!("{:02}", ws.idx)`).

- [ ] **Step 4: Run and see them pass** — expected: 4 passed.

- [ ] **Step 5: Render** a flex row with `gap(px(12.))`; each workspace is a `div` with `pt(px(5.))`, `pb(px(3.))`, `border_b_2()`, and `border_color` `ACCENT` when focused, `gpui::transparent_black()` otherwise (so items keep the same height). Text colour: Focused → `ACCENT`, Occupied → `TEXT`, Empty → `MUTED`. Fallback `niri unavailable` stays, in `MUTED`.

- [ ] **Step 6: Verify and show the diff.**

---

### Task 4: Battery readout and meter

**Files:**
- Modify: `src/battery.rs`

**Interfaces:**
- Consumes: `dither::meter(fill: f32)`, `theme::{MUTED, EMPHASIS}`, `upower::{Battery, State}`.
- Produces: `fn battery_parts(battery: &upower::Battery) -> (&'static str, String)` returning `(label, percent)`; `fn fill(battery: &upower::Battery) -> f32`. Remove `format_battery`.

- [ ] **Step 1: Replace the two existing tests with**

```rust
#[test] fn discharging_reads_bat()            // 91.6, Discharging → ("BAT", "92%")
#[test] fn charging_reads_chg()               // 40.0, Charging → ("CHG", "40%"); PendingCharge also "CHG"
#[test] fn full_reads_bat()                   // 100.0, FullyCharged → ("BAT", "100%")
#[test] fn fill_is_clamped()                  // fill of 140.0 → 1.0; of -3.0 → 0.0; of 50.0 → 0.5
#[test] fn unknown_upower_state_is_unknown()  // keep: State::from(42) == State::Unknown
```

- [ ] **Step 2: Run and see them fail** — `devenv shell -- cargo test battery`.

- [ ] **Step 3: Implement `battery_parts` and `fill`.**

- [ ] **Step 4: Run and see them pass** — expected: 5 passed.

- [ ] **Step 5: Render** a flex row, `gap(px(8.))`, items centred: label in `MUTED` at `px(11.)`, percent in `EMPHASIS`, then `dither::meter(fill)`. With no battery: `BAT` in `MUTED` then `--` in `MUTED`.

- [ ] **Step 6: Verify, then check it on screen**

Run the Global Constraints commands. Then stop any running Bark, run `devenv shell -- cargo run` inside the niri session, and confirm by eye (or a `grim -g "0,0 1920x40"` screenshot): 30px bar, one bottom border line, `18:22  THU 10 DEC` on the left, `01 02 03 04` centred with the focused one violet and underlined, `BAT 91%` plus a dithered violet meter on the right. Show `git diff --stat`.

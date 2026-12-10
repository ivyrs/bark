# Niri Widgets Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Window title and keyboard layout widgets fed by Bark's single niri stream.

**Architecture:** `niri::watch` sends `Snapshot { workspaces, windows, keyboard }` built from `EventStreamState`; `NiriState` (entity) holds `Option<Snapshot>`; `Workspaces`, `WindowTitle` and `KeyboardLayout` views observe it.

**Tech Stack:** GPUI 0.3.0, niri-ipc 26.4 (`state::EventStreamState`).

**Spec:** `docs/superpowers/specs/2026-12-10-niri-widgets-design.md`

## Global Constraints

- AGENTS.md rules; `compositors/niri.rs` stays GPUI-free.
- fmt, clippy `--all-targets` (no warnings), test — green at the end; one commit `feat: window title and keyboard layout widgets`.

## Review Focus

1. **Window closes while it is the active one** (snapshot names an id missing from `windows`): title hides, no panic — tested in Task 2.
2. **Window with no title** (`title: None`): hidden — tested in Task 2.
3. **Single layout**: widget hidden — tested in Task 3.
4. **`current_idx` out of range** (niri races a config reload): hidden — tested in Task 3.
5. **Non-ASCII layout name without parentheses** (`Ελληνικά`): first three characters, not bytes — tested in Task 3.

---

### Task 1: Snapshot stream and NiriState

**Files:** Modify `src/compositors/niri.rs`; create `src/niri_state.rs`; modify `src/workspaces.rs`, `src/main.rs`.

**Interfaces:**
- Produces: `niri::Snapshot { pub workspaces: Vec<Workspace>, pub windows: HashMap<u64, Window>, pub keyboard: Option<KeyboardLayouts> }` (`Clone, Debug, Default`); `niri::watch(sender: &UnboundedSender<Snapshot>) -> Result<()>` replacing `watch_workspaces` (workspaces sorted by `idx`).
- Produces: `niri_state::NiriState` with `new(cx)` (today's `WorkspaceList::new` body) and `pub fn snapshot(&self) -> Option<&Snapshot>`.
- `Workspaces::new(state: Entity<NiriState>, output: Option<String>, cx)`; behaviour unchanged, existing tests stay green.

- [ ] Step 1: Move and rename; run `cargo test` — all existing tests pass.

### Task 2: Window title

**Files:** Create `src/window_title.rs`; modify `src/main.rs` (centre slot: `flex`, `gap(px(16.))`, workspaces then title).

**Interfaces:** `fn active_title<'a>(snapshot: &'a Snapshot, output: Option<&str>) -> Option<&'a str>`; `pub struct WindowTitle` with `new(state: Entity<NiriState>, output: Option<String>, cx)`.

- [ ] Step 1: Failing tests

```rust
#[test] fn uses_the_active_workspace_on_this_output()  // eDP-1 active ws → window 36 "emacs"; DP-1 focused ws → window 3 "discord"; Some("eDP-1") → "emacs"
#[test] fn unknown_output_uses_the_focused_workspace() // same snapshot, None → "discord"
#[test] fn empty_workspace_has_no_title()             // active ws with active_window_id None → None
#[test] fn missing_window_has_no_title()              // active_window_id Some(99), not in windows → None
#[test] fn untitled_window_has_no_title()             // window title None → None
```

- [ ] Step 2: Run, see them fail. Step 3: Implement. Step 4: Run, see them pass.
- [ ] Step 5: Render: `max_w(px(480.))`, `overflow_hidden()`, `whitespace_nowrap()`, `text_ellipsis()`, `TEXT`; nothing (empty `div`) when `None`.

### Task 3: Keyboard layout

**Files:** Create `src/keyboard.rs`; modify `src/main.rs` (end slot: `gap(px(16.))`, battery then keyboard layout).

**Interfaces:** `fn short_label(name: &str) -> String`; `fn current_label(layouts: &KeyboardLayouts) -> Option<String>`; `pub struct KeyboardLayout` with `new(state: Entity<NiriState>, cx)`.

- [ ] Step 1: Failing tests

```rust
#[test] fn uses_first_word_in_parentheses()     // "English (UK, Macintosh)" → "UK"; "English (US)" → "US"
#[test] fn falls_back_to_three_letters()        // "German" → "GER"
#[test] fn counts_characters_not_bytes()        // "Ελληνικά" → "ΕΛΛ"
#[test] fn single_layout_is_hidden()            // names ["English (US)"], idx 0 → None
#[test] fn current_layout_is_labelled()         // names [UK…, US], idx 1 → Some("US")
#[test] fn out_of_range_index_is_hidden()       // names [UK…, US], idx 5 → None
```

- [ ] Step 2: Run, see them fail. Step 3: Implement. Step 4: Run, see them pass.
- [ ] Step 5: Render the label in `ACCENT`; nothing when `None`.
- [ ] Step 6: fmt, clippy, test; run on niri and check both bars (title per output, `UK` at the right); switch layout with `niri msg action switch-layout next` and back to see it change; commit.

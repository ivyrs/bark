# Bar Per Output Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One hairline bar per output, each showing its own output's workspaces, following hotplug.

**Architecture:** A shared `WorkspaceList` entity owns the single niri event stream; each bar's `Workspaces` view observes it and filters by its output name. `main.rs` keeps a GPUI global mapping `DisplayId` to the bar window, opens bars for `cx.displays()` at startup and on `DisplayEvent::Added`, and closes them on `Removed`. Display-to-output matching compares GPUI's display UUID with a UUIDv5 of each niri output name.

**Tech Stack:** GPUI 0.3.0, niri-ipc 26.4, `uuid` 1.x with `v5` (already in the dependency tree; becomes a direct dependency).

**Spec:** `docs/superpowers/specs/2026-12-10-bar-per-output-design.md`

## Global Constraints

- AGENTS.md: no `unwrap`/`expect` on runtime paths; `compositors/niri.rs` stays GPUI-free.
- Ivy asked for commits this session: commit at the end of the piece (one commit), not per task.
- Green before finishing: `devenv shell -- cargo fmt --check`, `cargo clippy --all-targets` (no warnings), `cargo test`.
- The niri `Outputs` request runs on `cx.background_spawn`, never on the foreground executor.

## Review Focus

1. **Display with no matching niri output** (GPUI changes its UUID scheme, or niri is down): the bar still opens, logs one warning naming the display, and shows all workspaces — tested in Task 1 (`output_for` returns `None`) and Task 3 (`None` output means no filtering).
2. **niri unavailable at startup:** output names come back empty; every bar opens with the fallback and shows `niri unavailable`. Checked in Task 3's on-screen step by reading the code path.
3. **Output removed while its bar is open:** the bar's window is removed and dropped from the global map, no panic if it is already gone (`update` error is ignored with a log line).
4. **Same display added twice** (GPUI reports Added for a known id): no second bar — `open_bar` returns early when the map already has the id.
5. **Window open fails on one output:** log it; quit only when no bar is open at all.

---

### Task 1: Match displays to niri outputs

**Files:**
- Modify: `Cargo.toml` (add `uuid = { version = "1", features = ["v5"] }`)
- Modify: `src/compositors/niri.rs` (add `output_names`)
- Create: `src/outputs.rs` (matching; GPUI-free)

**Interfaces:**
- Produces: `compositors::niri::output_names() -> color_eyre::Result<Vec<String>>` (one `Request::Outputs` on a fresh socket; names are the map keys, sorted).
- Produces: `outputs::output_uuid(name: &str) -> uuid::Uuid` and `outputs::output_for(display: uuid::Uuid, names: &[String]) -> Option<String>`.

- [ ] **Step 1: Failing tests in `src/outputs.rs`**

```rust
#[test] fn uuid_is_v5_of_the_name_in_the_dns_namespace() // output_uuid("eDP-1") == Uuid::new_v5(&Uuid::NAMESPACE_DNS, b"eDP-1")
#[test] fn finds_the_matching_name()   // output_for(output_uuid("DP-1"), &["eDP-1","DP-1"]) == Some("DP-1")
#[test] fn no_match_is_none()          // output_for(output_uuid("HDMI-A-1"), &["eDP-1"]) == None
```

- [ ] **Step 2: Run, see them fail** — `devenv shell -- cargo test outputs`.
- [ ] **Step 3: Implement** `output_uuid`, `output_for`, and `niri::output_names` (match `Response::Outputs(map)`; other replies become `eyre!` errors like `watch_workspaces` does).
- [ ] **Step 4: Run, see them pass** — 3 passed.

---

### Task 2: Shared workspace list and per-output view

**Files:**
- Modify: `src/workspaces.rs`

**Interfaces:**
- Produces: `pub struct WorkspaceList` with `pub fn new(cx: &mut Context<Self>) -> Self` (moves today's channel + niri thread + receive loop here; field `workspaces: Option<Vec<Workspace>>`).
- Produces: `pub struct Workspaces` with `pub fn new(list: Entity<WorkspaceList>, output: Option<String>, cx: &mut Context<Self>) -> Self`; it calls `cx.observe(&list, |_, _, cx| cx.notify()).detach()`.
- Produces: `fn on_output<'a>(workspaces: &'a [Workspace], output: Option<&str>) -> Vec<&'a Workspace>`; `Look` gains `Active`.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn active_on_unfocused_output_is_active()  // is_active, !is_focused, Some(window) → Look::Active
#[test] fn focused_wins_over_active()              // is_active && is_focused → Look::Focused
#[test] fn keeps_only_this_outputs_workspaces()    // [eDP-1 #1, DP-1 #1, eDP-1 #2], Some("eDP-1") → idx [1, 2]
#[test] fn no_output_keeps_everything()            // same input, None → 3 items
```
(The test helper gains `output` and `is_active` parameters; existing tests keep passing.)

- [ ] **Step 2: Run, see them fail.**
- [ ] **Step 3: Implement.** `look` order: Focused, Active, Occupied, Empty. `item` styles Active as `TEXT` text with a `STRONG` underline.
- [ ] **Step 4: Run, see them pass.**

---

### Task 3: One bar per display, following hotplug

**Files:**
- Modify: `src/main.rs`

**Interfaces:**
- Consumes: Task 1 and Task 2 interfaces.
- Produces: `struct Bars { list: Entity<WorkspaceList>, windows: HashMap<DisplayId, AnyWindowHandle> }` as a GPUI `Global`; `fn open_bar(display: DisplayId, output: Option<String>, cx: &mut App)`; `fn close_bar(display: DisplayId, cx: &mut App)`; `Bar::new(list, output, cx)`.

- [ ] **Step 1: Implement**
  - `main`: in `application().run`, create the `WorkspaceList` entity, `cx.set_global(Bars { .. })`, then `open_all(cx)`, then `cx.observe_displays(..).detach()` mapping `Added(id)` to opening that display and `Removed(id)` to `close_bar`.
  - Opening: `cx.background_spawn` `niri::output_names()` (log the error and use an empty list on failure), then on the foreground, for each display `uuid()` → `outputs::output_for`; `None` logs `no niri output matches display {id:?}; showing all workspaces`.
  - `open_bar`: return early if `Bars.windows` has the id; `WindowOptions.display_id = Some(display)`; on success insert the handle; on failure log, and `cx.quit()` only if `Bars.windows` is empty.
  - `close_bar`: remove from the map and `window.remove_window()` through `handle.update`.
- [ ] **Step 2: Verify** fmt, clippy, tests.
- [ ] **Step 3: On screen** — run against niri: one bar on eDP-1 reading `01 02 03` (no DP-1 `01`); `niri msg layers` lists one `bark` surface per connected output. If a second output is available, plug it in and see a second bar open.
- [ ] **Step 4: Commit** `feat: one bar per output`.

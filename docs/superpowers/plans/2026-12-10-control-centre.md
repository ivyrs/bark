# Control Centre (6a) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The control centre panel with toggles, sliders, media and session actions.

**Spec:** `docs/superpowers/specs/2026-12-10-control-centre-design.md`

## Global Constraints

AGENTS.md rules; service modules stay GPUI-free; fmt/clippy/test green per task; commit per task.

## Review Focus

1. **Toggle while the service is missing** (no BlueZ adapter): tile shows `n/a`, click does nothing, no panic.
2. **Caffeine and Bark exiting**: documented limitation; swayidle stays stopped until restarted.
3. **Slider dragged past its ends**: clamps 0–100 — tested.
4. **Shutdown single click**: only arms; second click within 3s fires — tested (pure arm state).
5. **Panel open on an output that goes away**: window closed with the output, toggle reopens on the focused one.

### Task 1: Shared service state
Move each watcher (network, bluetooth, volume, media, battery) into a `…State` entity created once in a `Services` global; bar views take the entity and observe it. Existing tests stay green; on screen the bar is unchanged.

### Task 2: Controls (GPUI-free)
`nm::set_wireless(bool)` + `Network.wireless`; `bluez` state gains `powered` + `set_powered(bool)`; `pulse::set_volume(percent)`; `mpris::control(player, Action)`; `brightness::{read, set}` (sysfs + logind); `caffeine::{active, set}` (systemd user unit); `session::{logout, lock_and_suspend, reboot, shutdown}`. Pure pieces tested: `slider_value(x, width)` clamps, `percent_to_raw`, brightness `fraction`↔raw, `Arm` state machine.

### Task 3: Panel
`control_centre.rs`: window, Esc/click-outside/toggle, tiles, sliders, media card, session row; `bark msg control-centre`. Verify live; commit.

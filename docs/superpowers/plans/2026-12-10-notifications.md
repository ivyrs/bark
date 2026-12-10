# Notifications Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Bark as the notification daemon with ditherpunk toasts.

**Architecture:** `notifyd.rs` (GPUI-free) serves the D-Bus interface and sends `Event::{Show, Close}` over a channel; it returns a `Daemon` handle for emitting `NotificationClosed`/`ActionInvoked`. `toasts.rs` keeps a pure `Stack` (ordering, queueing, expiry; unit-tested) inside a GPUI entity that owns one layer-shell window, ticking at 10 Hz while toasts are visible.

**Tech Stack:** zbus 6 server API, GPUI 0.3 layer shell (`Window::resize`).

**Spec:** `docs/superpowers/specs/2026-12-10-notifications-design.md`

## Global Constraints

AGENTS.md rules; fmt/clippy/test green; one commit `feat: notification daemon and toasts`. Do not change noctalia's config; test on a private session bus.

## Review Focus

1. **Name already owned** (noctalia running): logged once, no toasts, rest of Bark unaffected.
2. **Burst of notifications**: only three shown; queued ones don't expire unseen — tested.
3. **Replace of a toast that already expired**: treated as new — tested.
4. **Markup or entities in body** (`<b>hi</b> &amp;`): shown as `hi &` — tested.
5. **Focused output unknown** (niri down): window opens on GPUI's default display.

---

### Task 1: D-Bus daemon (`src/notifyd.rs`)

**Interfaces:** `Urgency { Low, Normal, Critical }`; `Notification { id: u32, app: String, summary: String, body: String, has_default: bool, urgency: Urgency, timeout: Option<Duration> }`; `Event { Show(Notification), Close(u32) }`; `CloseReason { Expired = 1, Dismissed = 2 }`; `pub async fn serve(sender: UnboundedSender<Event>) -> Result<Daemon>`; `Daemon::closed(&self, id: u32, reason: CloseReason)`, `Daemon::invoked(&self, id: u32)` (both async, log errors). Pure: `timeout(expire_timeout: i32, urgency: Urgency) -> Option<Duration>`, `has_default(actions: &[String]) -> bool`, `plain(text: &str) -> String`, `urgency(byte: Option<u8>) -> Urgency`.

- [ ] Failing tests: `default_timeout_is_five_seconds` (-1), `explicit_timeout_in_ms` (2500), `zero_never_expires`, `critical_never_expires` (-1 + Critical), `default_action_detected` (["default","Open","x","X"] → true; ["x","X"] → false; ["X","default"] label-only → false), `strips_markup_and_entities` ("<b>hi</b> &amp; &lt;3" → "hi & <3"), `urgency_bytes` (0 Low, 1/None Normal, 2 Critical).
- [ ] Implement.

### Task 2: Toast stack (`src/toasts.rs`, pure part)

**Interfaces:** `Stack` with `show(&mut self, note: Notification)`, `close(&mut self, id: u32) -> bool`, `tick(&mut self, now: Instant) -> Vec<u32>` (marks newly visible toasts shown, removes and returns expired visible ids), `visible(&self) -> &[Toast]`; `Toast { note, shown_at: Option<Instant> }`; `fn age_label(elapsed: Duration) -> String`; `fn remaining(toast: &Toast, now: Instant) -> f32`.

- [ ] Failing tests: `newest_first`, `at_most_three_visible`, `queued_toasts_do_not_expire`, `visible_toast_expires_after_timeout`, `replace_updates_in_place_and_restarts`, `replacing_a_gone_toast_adds_it`, `never_expiring_stays`, `close_removes`, `age_labels` (10s → "NOW", 125s → "2M", 2h → "2H"), `remaining_runs_down` (half the timeout → 0.5).
- [ ] Implement.

### Task 3: Toast window and wiring

**Files:** `src/toasts.rs` (entity + render), `src/dither.rs` (`strip(fill: f32)`: full-width, 4px, 2px cells), `src/theme.rs` (`SANS_FONT = "Aporetic Sans"`, `DANGER = 0xff9285`), `src/main.rs`.

- [ ] Entity `Toasts` (global handle) receives events; opens the window on the focused output (niri snapshot's focused workspace output, matched with `outputs::output_uuid`) when the first toast arrives, `resize`s it to `380 x (92n + 8(n-1))` on every change, removes it when empty; ticks every 100 ms while open; click → `invoked` (if default) + `closed(Dismissed)`; expiry → `closed(Expired)`.
- [ ] fmt, clippy, test; on a private session bus: send normal, critical, replacing and five-at-once notifications with `busctl --address`; click one; screenshot; commit.

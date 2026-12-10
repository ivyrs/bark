# IPC and Config Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `bark msg …` commands over D-Bus and a TOML config applied at start and on reload.

**Architecture:** `config.rs` (GPUI-free, serde + toml) parses and loads; the UI keeps it in a `Settings` global. `ipc.rs` (GPUI-free) serves `rs.ivy.Bark` and implements the client. Config-dependent behaviour moves to the UI side so services stay config-free: mpris sends every playing track with its player, the media view filters; notifyd sends `Expire::{Default, Never, After}`, the toasts resolve `Default`.

**Tech Stack:** `serde` (derive), `toml` 1 — both already in the dependency tree; zbus 6.

**Spec:** `docs/superpowers/specs/2026-12-10-ipc-config-design.md`

## Global Constraints

AGENTS.md rules; fmt/clippy/test green; one commit `feat: bark msg commands and a config file`.

## Review Focus

1. **Typo in config** (`[bar] egde = "top"`): reload reports the unknown field and keeps the running config — tested (parse error).
2. **No config file**: defaults, no error — tested.
3. **`bark msg` with Bark not running**: clear message, exit 1.
4. **`dismiss` with no toasts**: no-op.
5. **Edge change on reload with toasts open**: bars reopen; toasts unaffected.

---

### Task 1: Pure logic, test first

- `config::parse(text: &str) -> Result<Config>`; tests `empty_is_defaults`, `full_example`, `unknown_key_is_an_error`, `bad_edge_is_an_error`.
- `ipc::Command::parse(arg: &str) -> Option<Command>`; test `parses_commands`.
- `keyboard::current_label(layouts, labels: &HashMap<String, String>)`; test `configured_label_wins`.
- `mpris::is_ignored(bus_name, ignore: &[String])`; media `choose(playing, ignore)`; tests `configured_players_are_ignored`, `playerctld_is_always_ignored`, `chooses_first_not_ignored`.
- `notifyd::Expire` + `toasts::resolve(expire, default) -> Option<Duration>`; tests `default_uses_configured_timeout`, `never_is_none`.
- `toasts::suppressed(dnd: bool, urgency) -> bool`; test `dnd_drops_all_but_critical`.

### Task 2: Wiring

- `Settings` global; `Bar` and toasts read it; `reload` re-parses, sets the global, `refresh_windows`, reopens bars if the edge changed.
- `ipc::serve` channel → `main` handles commands; `bark msg` client path in `main` before the instance lock.
- Bar edge: anchor and the border side follow `edge`.
- DND tag in the bar (observes `Toasts`).
- Verify on the real session: `bark msg dnd` shows the tag, `dismiss`/`dismiss-all` on live toasts, `reload` with a config setting `gb`/`us` labels and then a typo; commit; update niri binds suggestion for Ivy (not edited by Bark).

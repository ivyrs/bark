# Bark contributor guide

## Project

Bark is a small Rust and GPUI desktop shell for the niri Wayland compositor.
The intended scope is a minimal bar, launcher, wallpaper-derived themes, niri
support, and possible future Mango and Keymapp/ZSA integration.

Keep the architecture proportional to that scope. Prefer a direct solution
over frameworks, generic traits, service containers, or speculative backend
abstractions.

## Current structure

- `src/main.rs`: GPUI application, one layer-shell bar per display (opened and
  closed on hotplug), top-level `Bar` view, the `Settings` global, `bark msg`
  handling and reload, and the single-instance lock. Bark sets
  `QuitMode::Explicit`: closing every bar must not quit it.
- `src/config.rs`: `~/.config/bark/config.toml` (GPUI-free, serde + toml).
- `src/ipc.rs`: the `rs.ivy.Bark` D-Bus interface behind `bark msg` (GPUI-free).
- `src/control_centre.rs`: the control centre panel (overlay surface under the
  bar; toggles, sliders, media card, session actions).
- `src/calendar.rs`: a small iCalendar reader for vdirsyncer storage (events,
  simple repeat rules, month grid; GPUI-free).
- `src/brightness.rs`, `src/caffeine.rs`, `src/session.rs`: GPUI-free helpers
  for the panel (logind backlight, swayidle unit, logout/suspend/power).
- `src/theme.rs`: palette (Solai Dusk dark), font and bar metrics as constants.
- `src/dither.rs`: ordered (Bayer) dithering and the dithered meter element.
- `src/wallpaper.rs`: the wallpaper pipeline (noise or photo field, tone,
  Bayer dither, dissolve frames, pixels; GPUI-free).
- `src/backdrop.rs`: one background layer-shell surface per display showing
  the wallpaper rendered at its physical size, the shared `WallpaperState`
  (generation and change timer), the dissolve between wallpapers and the
  drift loop that moves generated ones.
- `src/icon.rs`: pixel-art icons drawn on the dithering grid (16x16 box).
- `src/clock.rs`: clock view and its timer task.
- `src/battery.rs`: battery view.
- `src/upower.rs`: UPower D-Bus client for the battery (GPUI-free, like the
  compositor modules).
- `src/pulse.rs` / `src/volume.rs`: default sink volume over the PulseAudio
  protocol (GPUI-free service) and its view.
- `src/mpris.rs` / `src/media.rs`: now playing from MPRIS players (GPUI-free
  service) and its view.
- `src/nm.rs` / `src/network.rs`: NetworkManager primary connection and VPN
  state (GPUI-free service) and its view.
- `src/bluez.rs` / `src/bluetooth.rs`: connected BlueZ devices (GPUI-free
  service) and its view.
- `src/notifyd.rs` / `src/toasts.rs`: the notification daemon
  (`org.freedesktop.Notifications`, GPUI-free) and its toast stack and window.
  It never takes the name from a running daemon.
- `src/niri_state.rs`: niri state shared by every bar; owns the single niri
  event stream.
- `src/workspaces.rs`: each bar's per-output workspace view.
- `src/window_title.rs`: active window title for a bar's output.
- `src/keyboard.rs`: current keyboard layout label.
- `src/outputs.rs`: matches GPUI displays to niri outputs by connector name.
- `src/plugins/`: optional features behind cargo features, one folder per
  plugin (`example` shows the shape). `mod.rs` holds config parsing
  (`[plugins.<name>]`) and one function per hook; a plugin touches nothing
  else. Add a hook only when a plugin needs it. Nix: `services.bark.plugins`
  builds Bark with the matching features.
- `src/compositors/niri.rs`: niri IPC and workspace data.

Keep compositor modules free of GPUI concerns. UI modules may consume
compositor data. Do not introduce a shared compositor trait until a second
backend actually exists.

## Rust and GPUI guidelines

- Use Rust 2024 and preserve `unsafe_code = "forbid"`.
- Treat Clippy's pedantic lints as review prompts, not absolute design rules.
- Prefer explicit runtime fallbacks over crashing the whole bar with
  `unwrap()` or `expect()`.
- Keep UI state in GPUI entities and update it on the foreground executor.
  Never block it with niri's event stream; read that on its own thread and
  hand data back through a channel awaited in `cx.spawn`.
- `Entity<T>` clones are reference-counted handles, not duplicate views.
  Call `cx.notify()` after changing state a view renders.
- Prefer facilities GPUI already provides (executors, timers) and crates
  already in its dependency tree before adding new ones.
- Add dependencies only when they materially simplify a real requirement.

## Development workflow

Run before considering a change complete:

```sh
cargo fmt --check
cargo check
cargo clippy
```

Run `cargo test` when tests exist or when a change affects testable logic.

Bark holds an exclusive lock on `$XDG_RUNTIME_DIR/bark.lock`; a second
invocation exits immediately, so stop the running process before testing a
newly compiled binary. Keep that guard in `main()`.

## Working style

- Make small, reviewable edits; do not rewrite whole files unnecessarily.
- Explain compiler errors and Rust/GPUI concepts before applying a fix.
- Prefer hints and incremental steps when mentoring the project owner.
- Avoid unrelated cleanup and speculative features.
- Preserve module boundaries unless a concrete responsibility requires a new
  one.

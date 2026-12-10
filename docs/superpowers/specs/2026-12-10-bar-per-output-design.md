# One bar per output (piece 2)

## Intent

Ivy uses up to three outputs (eDP-1, DP-1, WL-1). Bark opens a single bar
today, and that bar shows every workspace niri knows about, including the
workspaces niri keeps for an unplugged output (so it reads `01 01 02 03`).
Each output should get its own hairline bar showing its own workspaces.

## Goals

- At startup, one bar on every connected output.
- Hotplug: a bar opens when an output appears and closes when it goes away
  (GPUI `App::observe_displays`).
- Each bar's workspaces are only those whose niri `output` is that bar's
  output.
- Styles: focused workspace keeps `ACCENT` text plus `ACCENT` underline; the
  workspace that is active on an output without focus gets `TEXT` text and a
  `STRONG` underline; occupied and empty are unchanged.
- Clock and battery appear on every bar.
- One niri event-stream connection feeds every bar.

## Non-goals

- Configuring which outputs get bars; per-output widget sets.
- Urgent workspace styling.

## Approaches (for matching a GPUI display to a niri output)

- **By name (chosen):** GPUI's Wayland display UUID is
  `Uuid::new_v5(NAMESPACE_DNS, wl_output name)`, and the wl_output name is
  the connector name niri uses (`eDP-1`). Bark computes the same UUID for each
  niri output name and matches exactly. Risk: this is a GPUI implementation
  detail. A unit test pins Bark's side; if GPUI ever changes its side, no
  output matches, Bark logs a warning and that bar falls back to showing all
  workspaces.
- By geometry (rejected): compare niri's logical output rectangles with GPUI
  display bounds. Public APIs only, but breaks for mirrored or overlapping
  outputs and on scaling mismatches.

## Constraints

- AGENTS.md rules; compositor module stays GPUI-free.
- Output names come from niri's `Outputs` request, made off the foreground
  executor.

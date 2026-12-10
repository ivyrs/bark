# Hairline bar (piece 1 of the ditherpunk shell)

## Intent

Ivy wants Bark to grow, piece by piece, into a full desktop shell that
replaces noctalia, whose look they dislike. The target look is "ditherpunk",
modelled on https://solai.style: flat near-black surfaces, 1px borders, square
corners, Iosevka labels, a single accent, and ordered dithering wherever a
gradient would otherwise appear. Mockups: albedo artifact `z0p88fabjcgv`.

This first piece restyles the bar that already exists. It lays the
foundation (theme, dithering) that later pieces reuse.

## Agreed order of pieces

1. Hairline bar restyle (this document).
2. One bar per output.
3. Bar widgets: active window and keyboard layout (niri IPC), then volume,
   media (MPRIS), network, bluetooth, tray.
4. Notifications daemon.
5. Launcher.
6. Control centre.
7. Wallpaper and wallpaper-derived themes and templates.
8. OSD, session menu, polkit agent, night light, and similar.

Bark's bar runs alongside noctalia meanwhile; noctalia's bar is turned off
(`[bar] order = []`) and Bark takes the top edge.

## Goals

- Bar direction A, "hairline", in Solai's Dusk dark palette.
- Bar 30px tall, `canvas` background, 1px `border` line on the edge facing
  windows (bottom edge for a top bar), 16px horizontal padding.
- Clock: `HH:MM` in `emphasis`, then the date as an uppercase label in
  `muted`, e.g. `18:22  THU 10 DEC`. Seconds are dropped.
- Workspaces: one element per workspace, labelled with a two-digit index
  (`01 02 03 04`), ordered by niri's index.
  - focused: `accent` text with a 2px `accent` underline
  - has windows (`active_window_id` is set): `text`
  - empty: `muted`
- Battery: `BAT` label in `muted`, percentage in `emphasis`, then a small
  dithered meter (about 34x8 px, drawn as 17x4 cells of 2px) filled to the
  percentage. When there is no battery, keep a text fallback.
- `src/theme.rs` holds the Dusk dark colours and font family names as
  constants in one place.
- Ordered (Bayer 8x8) dithering as a small, pure, unit-tested function that
  maps a value and a cell position to a palette level. Later pieces reuse it
  for sliders, album art and the wallpaper.
- Labels use Aporetic Sans Mono (installed; Iosevka-based). Sora is not
  needed until the panels arrive.

## Non-goals

- Configurable themes, flavours, light mode or wallpaper-derived colours
  (piece 7).
- Multiple outputs (piece 2).
- New widgets: media, active window, network, volume and the rest (piece 3).
- Bundling fonts into the binary.

## Anti-goals

- Rounded corners, blur, gradients drawn smoothly, or more than one accent.
- A generic theming or widget framework; `theme.rs` is plain constants.

## Constraints

- AGENTS.md: GPUI-free compositor and UPower modules, no `unwrap`/`expect`
  on runtime paths, `cargo fmt --check`, `cargo check`, `cargo clippy`, and
  `cargo test` for the dithering and formatting logic.
- GPUI 0.3.0; layer-shell window as today.

## Approaches considered

- **A, hairline** (chosen by Ivy): flat bar, one border, mono labels,
  accent underline. Closest to Solai.
- B, dither band: accent dithered into the wallpaper behind solid chips.
  Louder; rejected.
- C, islands: separate bordered, numbered blocks. More HUD-like; rejected.

## Dusk dark palette (from solai.style)

| name      | hex       |
|-----------|-----------|
| canvas    | `#141316` |
| panel     | `#252427` |
| raised    | `#373639` |
| border    | `#4a494c` |
| strong    | `#88878a` |
| text      | `#cbcace` |
| emphasis  | `#e3e2e6` |
| muted     | `#9e9da0` |
| accent    | `#a194d8` |
| highlight | `#e7daff` |
| support   | `#e19fd4` |

## Left to the builder

- Exact GPUI calls for the underline and the meter (a `canvas` element
  painting quads is expected).
- Text sizes: about 13px values, 11px uppercase labels with slight letter
  spacing if GPUI supports it; otherwise plain uppercase.

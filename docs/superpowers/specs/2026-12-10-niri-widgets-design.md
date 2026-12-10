# Niri bar widgets: window title and keyboard layout (piece 3a)

## Intent

First bar widgets from piece 3, the ones niri already provides. Placement
follows Ivy's noctalia bar and mockup A.

## Design (approved)

- One niri event stream feeds everything. `compositors/niri.rs` tracks
  workspaces, windows and keyboard layouts with niri-ipc's
  `EventStreamState` and sends a `Snapshot` of all three. The shared
  `WorkspaceList` entity becomes `NiriState` (`src/niri_state.rs`).
- Window title, centre slot after the workspaces: the title of the active
  window on the workspace that is active on this bar's output (the focused
  workspace when the output is unknown). `TEXT` colour, ellipsised at 480px,
  hidden when there is no window.
- Keyboard layout, far right after the battery, in `ACCENT`, hidden when
  fewer than two layouts are configured. Label: the first word inside the
  parentheses of niri's layout name, uppercased (`English (UK, Macintosh)` ->
  `UK`); names without parentheses use their first three letters, uppercased
  (`German` -> `GER`). Custom labels wait for a config file.

## Non-goals

App icons, app-id labels, click actions, custom layout labels.

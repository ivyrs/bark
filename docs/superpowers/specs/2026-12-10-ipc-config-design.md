# IPC and config (piece 5)

## Intent

Keybinds need to reach the running Bark (noctalia's `msg` commands stopped
working for notifications once Bark took over), and the values hard-coded so
far need a home Ivy can edit.

## Design (approved)

- IPC over D-Bus: Bark serves `rs.ivy.Bark` at `/rs/ivy/Bark` on the session
  bus with methods `Dismiss`, `DismissAll`, `ToggleDnd`, `Reload`.
  `bark msg <dismiss|dismiss-all|dnd|reload>` calls them and exits; a
  failed reload prints the error and exits 1; Bark not running exits 1.
- Do-not-disturb: non-critical notifications are dropped (reported closed as
  expired); critical ones still show. While on, an `ACCENT` `DND` tag starts
  the bar's right side. Not persisted.
- `dismiss` closes the newest visible toast without running its action;
  `dismiss-all` closes every toast.
- Config: `$XDG_CONFIG_HOME/bark/config.toml` (default `~/.config`):
  `[bar] edge = "top" | "bottom"`, `[keyboard.labels]` name → label,
  `[media] ignore = ["firefox"]` (bus-name substrings; `playerctld` is always
  ignored), `[notifications] timeout = 5` (seconds). Missing file or keys use
  defaults; unknown keys and bad values are errors. At startup an error logs
  and uses defaults; on reload it keeps the current config.
- Reload applies everything; an edge change reopens the bars.

## Approaches (IPC)

- D-Bus (chosen): zbus is already used throughout.
- Unix socket with a line protocol: no gain, another protocol to maintain.

## Non-goals

Watching the config file, themes/colours, persisting DND.

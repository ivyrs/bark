# Volume and media widgets (piece 3b)

## Design (approved)

- Volume: right side, before the battery. `VOL` label (`MUTED`, 11px), the
  percentage (`EMPHASIS`), then a dithered meter. Muted: `VOL MUTE` in
  `MUTED` with an empty meter. Unavailable: `VOL --`. Follows the default
  sink.
- Source: the PulseAudio protocol (served by pipewire-pulse) through the
  pure-Rust `pulseaudio` crate. A subscription socket on its own thread
  re-queries the default sink after each sink or server event; no polling.
- Media: left side after the clock, joined by a `/` in `BORDER`. `♪` in
  `MUTED`, then `Artist — Title` (artist first) in `TEXT`, ellipsised at
  360px. Shown only while something is playing.
- Source: MPRIS over the session bus with zbus. Bark listens for MPRIS
  `PropertiesChanged` and `NameOwnerChanged`, then re-reads the players and
  picks a playing one. `playerctld` (a proxy) and Firefox (Ivy's noctalia
  blacklist) are ignored.

## Approaches (volume)

- PulseAudio protocol, pure Rust (chosen).
- `pipewire-rs`: C library + clang at build time, far more code to follow the
  default sink and its volume curve.
- `pw-dump --monitor` subprocess: no crate, but parses an external JSON
  stream.

## Non-goals

Changing volume or controlling playback (comes with the control centre),
microphone, per-app volume, album art in the bar.

# Control centre (piece 6a: panel; 6b: calendar)

## Decisions (Ivy)

- One column, under the bar at the top right of the focused output, 380px
  wide (mockup artifact "bark — control centre", one-column layout).
- `bark msg control-centre` toggles it (`Mod+N`). Esc, a click outside,
  `Mod+N` again, or a session action closes it.
- Calendar (6b): events from vdirsyncer's local storage (what khal reads),
  not CalDAV.

## 6a contents

- Toggles: Wi-Fi radio (NetworkManager `WirelessEnabled`), Bluetooth adapter
  (`org.bluez.Adapter1.Powered`), do-not-disturb (same as `bark msg dnd`),
  caffeine (stops `swayidle.service` while on, starts it again when off;
  GPUI can't hold a Wayland idle inhibitor and swayidle ignores logind's).
- Sliders: volume (default sink, PulseAudio `SetSinkVolume`); brightness of
  the laptop backlight through logind `SetBrightness` (no root). External
  monitors through ddcutil are follow-up work: ddcutil sees no displays yet.
- Media card: dithered album art (local `file://` art; a dithered
  placeholder otherwise), title, artist, previous/play-pause/next over MPRIS.
- Session: logout (niri quit), lock + suspend (`desktop-lock`, then logind
  `Suspend`), reboot, shutdown (logind); shutdown needs a second click.

## Structure

Each service's state becomes one shared entity (network, bluetooth,
volume, media, battery) created once in a `Services` global; bar views and
the panel observe them. This also removes the per-bar duplicate watchers.

## Window

One transparent overlay layer surface covering the focused output's usable
area, keyboard `Exclusive` while open. The panel is drawn at its top right;
a click anywhere else in the surface closes it.

## Non-goals (6a)

Calendar (6b), Wi-Fi network picker, Bluetooth pairing, per-app volume,
ddcutil brightness, media seeking.

# Notifications (piece 4)

## Intent

Ivy uses notifications to glance and dismiss. Bark becomes the notification
daemon (replacing noctalia's), drawing ditherpunk toasts. No history.

## Design (approved)

- Bark owns `org.freedesktop.Notifications` on the session bus (zbus server)
  and implements `Notify`, `CloseNotification`, `GetCapabilities`
  (`body`, `actions`) and `GetServerInformation`, emitting
  `NotificationClosed` and `ActionInvoked`. If the name is taken (noctalia's
  daemon still on), Bark logs it and runs without toasts.
- Toasts: one transparent layer-shell window, top right of the focused
  output, under the bar (top margin bar height + 8, right 8), resized to fit
  the visible toasts. Newest on top, at most three visible; the rest queue
  and only start their timers once shown.
- A toast (380x92): `CANVAS` panel, 1px `BORDER`, 2px rule down the left
  (`ACCENT`, `DANGER` for critical). Header: app name in `ACCENT`, 11px
  uppercase mono, age (`NOW`, `2M`) in `MUTED` at the right. Summary in
  `EMPHASIS`, one line; body in `TEXT`, two lines, markup stripped. A
  dithered strip along the bottom empties as the timeout runs out.
- Timing: the app's timeout, or 5s for `-1`; `0` and critical urgency never
  expire.
- Click: runs the `default` action if offered, then dismisses.
- Replacing (`replaces_id` of a live toast) updates it in place and restarts
  its timer.
- Sans text uses Aporetic Sans (installed) until Sora is bundled.

## Approaches

- Bark as the daemon (chosen): full control of the look, retires a noctalia
  service.
- mako themed to match: no code, but no dithering and only approximate.

## Non-goals

History, do-not-disturb, sounds, app icons and images, extra action buttons.

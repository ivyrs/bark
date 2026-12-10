# Network and bluetooth widgets (piece 3c)

## Design (approved)

Right side, before volume (noctalia order: network, bluetooth, volume,
battery, layout).

- Network, from NetworkManager's primary connection:
  - wifi: `NET <connection name>` plus a dithered signal-strength meter
  - wired: `NET WIRED`
  - anything else connected: `NET <connection name>`
  - offline (no primary connection): `NET OFF`, all `MUTED`
- `VPN` tag in `ACCENT` after the network when an active connection is a
  NetworkManager VPN (`Vpn` true) or a NetworkManager WireGuard connection.
  `tun` devices such as Tailscale do not count (Ivy's call).
- Bluetooth, from BlueZ: hidden when nothing is connected; `BT <alias>` for
  one connected device, `BT <count>` for several.
- Both follow D-Bus change signals (NetworkManager and BlueZ
  `PropertiesChanged`, BlueZ `InterfacesAdded`/`InterfacesRemoved`) and
  re-read their state; no polling.

## Non-goals

Choosing networks, pairing, toggling radios (control centre), Tailscale
status, wired link speed.

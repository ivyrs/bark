# Network and Bluetooth Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Network and bluetooth widgets driven by NetworkManager and BlueZ signals.

**Architecture:** GPUI-free services `nm.rs` and `bluez.rs` (async zbus on the background executor, like `mpris.rs`) send state over channels to views `network.rs` and `bluetooth.rs`.

**Tech Stack:** zbus 6 (system bus).

**Spec:** `docs/superpowers/specs/2026-12-10-network-bluetooth-design.md`

## Global Constraints

AGENTS.md rules; fmt/clippy/test green; one commit `feat: network and bluetooth widgets`.

## Review Focus

1. **Tailscale up, no NM VPN**: no `VPN` tag — tested (`is_vpn("tun", false)` is false).
2. **Wifi with no active access point yet** (connecting): strength 0, meter empty, no panic — tested via `link`.
3. **NetworkManager not running**: `NET --` in `MUTED`; logged once.
4. **Bluetooth adapter off or BlueZ missing**: widget hidden.
5. **Device alias with odd characters / very long**: ellipsised at 160px.

---

### Task 1: Network

**Files:** create `src/nm.rs`, `src/network.rs`; modify `src/main.rs`.

**Interfaces:** `nm::Link { Offline, Wired, Wifi { name: String, strength: u8 }, Other { name: String } }`; `nm::Network { pub link: Link, pub vpn: bool }` (`Clone, Debug, PartialEq, Eq`); `fn link(kind: &str, name: String, strength: Option<u8>) -> Link`; `fn is_vpn(kind: &str, vpn_flag: bool) -> bool`; `pub async fn watch_network(sender: &UnboundedSender<Option<Network>>) -> Result<()>`; view: `fn network_parts(network: &Network) -> (String, Option<f32>)` (value text, meter fill).

- [ ] Failing tests: `wifi_is_wifi` ("802-11-wireless", Some(70) → Wifi 70), `wifi_without_access_point_is_zero` (None → strength 0), `ethernet_is_wired`, `other_kinds_keep_their_name` ("gsm" → Other), `tun_is_not_a_vpn`, `wireguard_is_a_vpn`, `nm_vpn_flag_is_a_vpn`, `wifi_parts` (→ ("Hydrangea", Some(0.7))), `wired_parts` (→ ("WIRED", None)), `offline_parts` (→ ("OFF", None)).
- [ ] Implement; render `NET` (`MUTED`, 11px) + value (`EMPHASIS`, `MUTED` when offline, max 160px ellipsised) + meter when `Some`, then `VPN` in `ACCENT` when `vpn`; `NET --` when `None`.

### Task 2: Bluetooth

**Files:** create `src/bluez.rs`, `src/bluetooth.rs`; modify `src/main.rs`.

**Interfaces:** `pub async fn watch_bluetooth(sender: &UnboundedSender<Vec<String>>) -> Result<()>` (aliases of connected devices, sorted); view: `fn bluetooth_value(names: &[String]) -> Option<String>`.

- [ ] Failing tests: `nothing_connected_is_hidden`, `one_device_shows_its_name`, `several_devices_show_a_count`.
- [ ] Implement; render `BT` + value (`EMPHASIS`, max 160px ellipsised); nothing when `None`.
- [ ] fmt, clippy, test; on screen (network shows `NET Hydrangea` + meter, no `VPN` with Tailscale up); commit; restart `bark-preview`.

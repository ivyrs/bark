# Volume and Media Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Volume and now-playing widgets, event driven.

**Architecture:** GPUI-free service modules `pulse.rs` (blocking thread, PulseAudio subscription) and `mpris.rs` (async zbus on the background executor) send values over channels; views `volume.rs` and `media.rs` render them, like `battery.rs`.

**Tech Stack:** `pulseaudio` 0.3 (new), zbus 6 (existing), futures executor.

**Spec:** `docs/superpowers/specs/2026-12-10-volume-media-design.md`

## Global Constraints

AGENTS.md rules; service modules GPUI-free; fmt/clippy/test green; one commit `feat: volume and media widgets`.

## Review Focus

1. **No default sink** (server reports none): `VOL --`, no panic.
2. **Volume above 100%** (PulseAudio allows boost): percent shows e.g. `150`, meter clamps — tested in Task 1.
3. **Player with no title**: treated as nothing playing — tested in Task 2.
4. **Player that stops answering D-Bus** while rescanning: skipped, others still considered.
5. **pipewire-pulse or the session bus missing**: widget shows its fallback (`VOL --` / hidden) and logs once.

---

### Task 1: Volume

**Files:** create `src/pulse.rs`, `src/volume.rs`; modify `Cargo.toml`, `src/main.rs`.

**Interfaces:** `pulse::Volume { pub percent: u32, pub muted: bool }` (`Clone, Copy, Debug, PartialEq, Eq`); `pulse::watch_volume(sender: &UnboundedSender<Option<Volume>>) -> Result<()>`; `fn percent(volumes: &[pulseaudio::protocol::Volume]) -> u32` (mean raw volume over `Volume::NORM`, as a rounded percentage; empty → 0); in `volume.rs`: `fn volume_parts(volume: &Volume) -> (&'static str, String)`, `fn fill(volume: &Volume) -> f32`.

- [ ] Failing tests: `full_scale_is_100` ([NORM, NORM] → 100), `averages_channels` ([NORM, 0] → 50), `no_channels_is_zero`, `boost_above_100_is_kept` (1.5×NORM → 150), `muted_reads_mute` (("VOL","MUTE")), `percent_reads_number` (62 → ("VOL","62")), `fill_clamps_and_mutes` (150 → 1.0; muted → 0.0).
- [ ] Implement; render as in the spec; wire into the end slot before the battery.

### Task 2: Media

**Files:** create `src/mpris.rs`, `src/media.rs`; modify `src/main.rs`.

**Interfaces:** `mpris::Track { pub artist: Option<String>, pub title: String }` (`Clone, Debug, PartialEq, Eq`); `fn is_ignored(bus_name: &str) -> bool`; `fn track(title: Option<String>, artists: Vec<String>) -> Option<Track>`; `pub async fn watch_media(sender: &UnboundedSender<Option<Track>>) -> Result<()>`; in `media.rs`: `fn format_track(track: &Track) -> String`.

- [ ] Failing tests: `ignores_playerctld_and_firefox` (`org.mpris.MediaPlayer2.playerctld`, `org.mpris.MediaPlayer2.firefox.instance_1_42` ignored; `org.mpris.MediaPlayer2.lark` kept), `empty_title_is_nothing` (Some("") / None → None), `joins_artists` (["A","B"] → artist "A, B"), `no_artists_is_none`, `formats_artist_first` ("Boards of Canada — Roygbiv"), `formats_title_alone`.
- [ ] Implement; render as in the spec; wire into the start slot after the clock.
- [ ] fmt, clippy, test; on screen with something playing and paused, and a volume change via `wpctl set-volume @DEFAULT_AUDIO_SINK@ 1%+` then back; commit.

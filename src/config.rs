//! `$XDG_CONFIG_HOME/bark/config.toml`.

use color_eyre::eyre::{Result, WrapErr};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::{env, fs, io};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    #[default]
    Top,
    Bottom,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bar {
    pub edge: Edge,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Keyboard {
    /// niri layout name -> label shown in the bar.
    pub labels: HashMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Media {
    /// Players whose bus name contains any of these are never shown.
    pub ignore: Vec<String>,
}

impl Default for Media {
    fn default() -> Self {
        Self {
            ignore: vec!["firefox".to_owned()],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Notifications {
    /// Seconds a toast stays when the app doesn't say.
    pub timeout: u64,
}

impl Default for Notifications {
    fn default() -> Self {
        Self { timeout: 5 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Calendar {
    /// Where vdirsyncer keeps calendars; `~/` is expanded. Defaults to
    /// `$XDG_DATA_HOME/calendars`.
    pub path: Option<String>,
    /// Calendars (directory names) to leave out.
    pub hide: Vec<String>,
}

impl Calendar {
    pub fn dir(&self) -> PathBuf {
        match &self.path {
            Some(path) => expand_home(path),
            None => env::var_os("XDG_DATA_HOME")
                .map_or_else(|| home().join(".local/share"), PathBuf::from)
                .join("calendars"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Generated fractal-noise clouds.
    Blobs,
    /// Generated flow lines.
    #[default]
    Flow,
    /// A random picture from `directory`.
    Photos,
    /// No wallpaper.
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Palette {
    /// The canvas and the accent.
    #[default]
    Duotone,
    /// The whole dither ramp.
    Ramp,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wallpaper {
    pub source: Source,
    /// Where `photos` looks; `~/` is expanded.
    pub directory: Option<String>,
    /// Seconds between new wallpapers; 0 means never.
    pub interval: u64,
    /// Cell size in logical pixels.
    pub cell: u32,
    pub palette: Palette,
    /// Added to the field after contrast, `-1.0..=1.0`.
    pub brightness: f32,
    /// Multiplies the field's distance from mid-grey.
    pub contrast: f32,
    /// Roughly how many large features span the longer side.
    pub scale: f32,
    /// Cells per minute the generated wallpaper drifts; 0 keeps it still.
    pub drift: f32,
    /// Frames a second while drifting.
    pub steps: u32,
    /// How much the noise octaves drift apart, so shapes change as they move.
    pub morph: f32,
}

impl Default for Wallpaper {
    fn default() -> Self {
        Self {
            source: Source::default(),
            directory: None,
            interval: 1800,
            cell: 4,
            palette: Palette::default(),
            brightness: -0.45,
            contrast: 0.5,
            scale: 3.0,
            drift: 30.0,
            steps: 6,
            morph: 0.3,
        }
    }
}

impl Wallpaper {
    pub fn directory(&self) -> Option<PathBuf> {
        self.directory.as_deref().map(expand_home)
    }
}

fn home() -> PathBuf {
    env::var_os("HOME").map_or_default(PathBuf::from)
}

/// `path` with a leading `~/` replaced by `$HOME/`.
fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => PathBuf::from(path),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub bar: Bar,
    pub keyboard: Keyboard,
    pub media: Media,
    pub notifications: Notifications,
    pub calendar: Calendar,
    pub wallpaper: Wallpaper,
    /// `[plugins.<name>]` tables, read by `plugins::parse`.
    pub plugins: BTreeMap<String, toml::Table>,
}

/// The longest wallpaper interval: a year. Anything longer would overflow
/// the timer's clock arithmetic.
const MAX_INTERVAL: u64 = 365 * 24 * 60 * 60;

/// Largest wallpaper cell, in logical pixels.
const MAX_CELL: u32 = 256;

/// Most frames a second a drifting wallpaper renders.
const MAX_STEPS: u32 = 30;

/// Largest `morph`, and fastest `drift` in cells a minute.
const MAX_MORPH: f32 = 2.0;
const MAX_DRIFT: f32 = 600.0;

pub fn parse(text: &str) -> Result<Config> {
    let mut config: Config = toml::from_str(text)?;
    config.wallpaper.interval = config.wallpaper.interval.min(MAX_INTERVAL);
    config.wallpaper.cell = config.wallpaper.cell.clamp(1, MAX_CELL);
    config.wallpaper.steps = config.wallpaper.steps.clamp(1, MAX_STEPS);
    // `clamp` passes NaN through, and infinity is no better a setting.
    let default = Wallpaper::default();
    let finite_or = |value: f32, fallback: f32| if value.is_finite() { value } else { fallback };
    config.wallpaper.morph = finite_or(config.wallpaper.morph, default.morph).clamp(0.0, MAX_MORPH);
    config.wallpaper.drift = finite_or(config.wallpaper.drift, default.drift).clamp(0.0, MAX_DRIFT);
    Ok(config)
}

pub fn path() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_default()
        .join("bark")
        .join("config.toml")
}

/// The config file, or the defaults when there is none.
pub fn load() -> Result<Config> {
    let path = path();
    match fs::read_to_string(&path) {
        Ok(text) => parse(&text).wrap_err_with(|| format!("in {}", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
        Err(error) => Err(error).wrap_err_with(|| format!("reading {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_is_defaults() -> Result<()> {
        let config = parse("")?;
        assert_eq!(config, Config::default());
        assert_eq!(config.bar.edge, Edge::Top);
        assert_eq!(config.media.ignore, vec!["firefox".to_owned()]);
        assert_eq!(config.notifications.timeout, 5);
        assert!(config.plugins.is_empty());
        assert_eq!(config.wallpaper, Wallpaper::default());
        assert_eq!(config.wallpaper.source, Source::Flow);
        assert_eq!(config.wallpaper.directory, None);
        assert_eq!(config.wallpaper.interval, 1800);
        assert_eq!(config.wallpaper.cell, 4);
        assert_eq!(config.wallpaper.palette, Palette::Duotone);
        assert!((config.wallpaper.brightness + 0.45).abs() < 1e-6);
        assert!((config.wallpaper.contrast - 0.5).abs() < 1e-6);
        assert!((config.wallpaper.scale - 3.0).abs() < 1e-6);
        assert!((config.wallpaper.drift - 30.0).abs() < 1e-6);
        assert_eq!(config.wallpaper.steps, 6);
        assert!((config.wallpaper.morph - 0.3).abs() < 1e-6);
        Ok(())
    }

    #[test]
    fn flow_source_parses() -> Result<()> {
        let config = parse("[wallpaper]\nsource = \"flow\"\n")?;
        assert_eq!(config.wallpaper.source, Source::Flow);
        let config = parse("[wallpaper]\nsource = \"blobs\"\n")?;
        assert_eq!(config.wallpaper.source, Source::Blobs);
        Ok(())
    }

    #[test]
    fn wallpaper_steps_are_clamped() -> Result<()> {
        assert_eq!(parse("[wallpaper]\nsteps = 0\n")?.wallpaper.steps, 1);
        assert_eq!(parse("[wallpaper]\nsteps = 99\n")?.wallpaper.steps, 30);
        assert_eq!(parse("[wallpaper]\nsteps = 12\n")?.wallpaper.steps, 12);
        Ok(())
    }

    #[test]
    fn wallpaper_morph_is_clamped() -> Result<()> {
        assert!((parse("[wallpaper]\nmorph = 5.0\n")?.wallpaper.morph - 2.0).abs() < 1e-6);
        assert!(parse("[wallpaper]\nmorph = -1.0\n")?.wallpaper.morph.abs() < 1e-6);
        assert!((parse("[wallpaper]\nmorph = 0.5\n")?.wallpaper.morph - 0.5).abs() < 1e-6);
        Ok(())
    }

    #[test]
    fn wallpaper_drift_is_clamped() -> Result<()> {
        assert!(parse("[wallpaper]\ndrift = -3.0\n")?.wallpaper.drift.abs() < 1e-6);
        assert!((parse("[wallpaper]\ndrift = 9999.0\n")?.wallpaper.drift - 600.0).abs() < 1e-6);
        assert!((parse("[wallpaper]\ndrift = 12.5\n")?.wallpaper.drift - 12.5).abs() < 1e-6);
        Ok(())
    }

    #[test]
    fn wallpaper_drift_and_morph_ignore_non_finite_values() -> Result<()> {
        let config = parse("[wallpaper]\ndrift = nan\nmorph = nan\n")?;
        assert_eq!(config.wallpaper, Wallpaper::default());
        let config = parse("[wallpaper]\ndrift = inf\nmorph = -inf\n")?;
        assert_eq!(config.wallpaper, Wallpaper::default());
        Ok(())
    }

    #[test]
    fn wallpaper_table_is_read() -> Result<()> {
        let config = parse(
            r#"
            [wallpaper]
            source = "photos"
            directory = "~/walls"
            interval = 0
            cell = 4
            palette = "ramp"
            "#,
        )?;

        let wallpaper = &config.wallpaper;
        assert_eq!(wallpaper.source, Source::Photos);
        assert_eq!(wallpaper.directory.as_deref(), Some("~/walls"));
        assert_eq!(wallpaper.interval, 0);
        assert_eq!(wallpaper.cell, 4);
        assert_eq!(wallpaper.palette, Palette::Ramp);
        let home = env::var_os("HOME").map_or_default(PathBuf::from);
        assert_eq!(wallpaper.directory(), Some(home.join("walls")));
        Ok(())
    }

    #[test]
    fn wallpaper_interval_is_at_most_a_year() -> Result<()> {
        let config = parse("[wallpaper]\ninterval = 99999999999\n")?;
        assert_eq!(config.wallpaper.interval, 31_536_000);
        Ok(())
    }

    #[test]
    fn wallpaper_cell_is_clamped() -> Result<()> {
        assert_eq!(parse("[wallpaper]\ncell = 0\n")?.wallpaper.cell, 1);
        assert_eq!(parse("[wallpaper]\ncell = 999\n")?.wallpaper.cell, 256);
        assert_eq!(parse("[wallpaper]\ncell = 8\n")?.wallpaper.cell, 8);
        Ok(())
    }

    #[test]
    fn bad_wallpaper_source_is_an_error() {
        assert!(parse("[wallpaper]\nsource = \"video\"\n").is_err());
    }

    #[test]
    fn full_example() -> Result<()> {
        let config = parse(
            r#"
            [bar]
            edge = "bottom"

            [keyboard.labels]
            "English (UK, Macintosh)" = "gb"
            "English (US)" = "us"

            [media]
            ignore = ["firefox", "chromium"]

            [notifications]
            timeout = 8

            [calendar]
            path = "/srv/calendars"
            hide = ["routines"]
            "#,
        )?;

        assert_eq!(config.bar.edge, Edge::Bottom);
        assert_eq!(
            config
                .keyboard
                .labels
                .get("English (US)")
                .map(String::as_str),
            Some("us")
        );
        assert_eq!(config.media.ignore, vec!["firefox", "chromium"]);
        assert_eq!(config.notifications.timeout, 8);
        assert_eq!(config.calendar.dir(), PathBuf::from("/srv/calendars"));
        assert_eq!(config.calendar.hide, vec!["routines"]);
        Ok(())
    }

    #[test]
    fn unknown_key_is_an_error() {
        let error = parse("[bar]\negde = \"top\"\n")
            .err()
            .map(|e| format!("{e:#}"));
        assert!(error.is_some_and(|e| e.contains("egde")));
    }

    #[test]
    fn bad_edge_is_an_error() {
        assert!(parse("[bar]\nedge = \"left\"\n").is_err());
    }
}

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
        let home = env::var_os("HOME").map_or_default(PathBuf::from);
        match &self.path {
            Some(path) => match path.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None => PathBuf::from(path),
            },
            None => env::var_os("XDG_DATA_HOME")
                .map_or_else(|| home.join(".local/share"), PathBuf::from)
                .join("calendars"),
        }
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
    /// `[plugins.<name>]` tables, read by `plugins::parse`.
    pub plugins: BTreeMap<String, toml::Table>,
}

pub fn parse(text: &str) -> Result<Config> {
    Ok(toml::from_str(text)?)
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
        Ok(())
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

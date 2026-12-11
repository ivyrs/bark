//! Compile-time plugins: folders under `src/plugins/<name>/`, each behind a
//! cargo feature of the same name. This file holds their config and, later,
//! one function per hook.

use crate::bluez;
use color_eyre::eyre::Result;
use gpui::{AnyElement, App, Global};
use std::collections::BTreeMap;

#[cfg(feature = "example")]
pub mod example;

/// Names of the plugins compiled into this build.
const NAMES: &[&str] = &[
    #[cfg(feature = "example")]
    "example",
];

/// Each compiled-in plugin's config.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    #[cfg(feature = "example")]
    pub example: example::Config,
}

impl Global for Settings {}

/// One plugin's table, or its defaults when the file has none.
#[cfg(feature = "example")]
fn table<T: serde::de::DeserializeOwned + Default>(
    tables: &BTreeMap<String, toml::Table>,
    name: &str,
) -> Result<T> {
    use color_eyre::eyre::WrapErr;

    match tables.get(name) {
        Some(table) => table
            .clone()
            .try_into()
            .wrap_err_with(|| format!("in [plugins.{name}]")),
        None => Ok(T::default()),
    }
}

/// The settings for every compiled-in plugin, and the names of the tables
/// that belong to plugins missing from this build.
// Without plugin features there is no table to fail on; the signature stays.
#[cfg_attr(not(feature = "example"), expect(clippy::unnecessary_wraps))]
pub fn parse(tables: &BTreeMap<String, toml::Table>) -> Result<(Settings, Vec<String>)> {
    let settings = Settings {
        #[cfg(feature = "example")]
        example: table(tables, "example")?,
    };
    let unknown = tables
        .keys()
        .filter(|name| !NAMES.contains(&name.as_str()))
        .cloned()
        .collect();
    Ok((settings, unknown))
}

/// What every compiled-in plugin adds under a Bluetooth device's row, in
/// plugin order.
// Without plugin features nothing reads the arguments or adds to the list.
#[cfg_attr(
    not(feature = "example"),
    expect(unused_variables, unused_mut, clippy::missing_const_for_fn)
)]
pub fn bluetooth_device(device: &bluez::Device, cx: &mut App) -> Vec<AnyElement> {
    let mut elements = Vec::new();
    #[cfg(feature = "example")]
    elements.extend(example::bluetooth_device(device, cx));
    elements
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;

    #[test]
    fn unknown_plugins_are_named() -> Result<()> {
        let config = config::parse("[plugins.airpods]\naddress = \"x\"\n")?;
        let (_, unknown) = parse(&config.plugins)?;
        assert_eq!(unknown, ["airpods"]);
        Ok(())
    }

    #[cfg(feature = "example")]
    #[test]
    fn example_table_is_read() -> Result<()> {
        let config = config::parse("[plugins.example]\nall = true\n")?;
        let (settings, unknown) = parse(&config.plugins)?;
        assert!(settings.example.all);
        assert_eq!(unknown, Vec::<String>::new());
        Ok(())
    }

    #[cfg(feature = "example")]
    #[test]
    fn missing_example_table_is_default() -> Result<()> {
        let (settings, unknown) = parse(&BTreeMap::new())?;
        assert!(!settings.example.all);
        assert_eq!(unknown, Vec::<String>::new());
        Ok(())
    }

    #[cfg(feature = "example")]
    #[test]
    fn bad_plugin_table_names_the_plugin() -> Result<()> {
        let config = config::parse("[plugins.example]\negde = 1\n")?;
        let Err(error) = parse(&config.plugins) else {
            panic!("a misspelt key should be rejected");
        };
        let error = format!("{error:#}");
        assert!(error.contains("plugins.example") && error.contains("egde"));
        Ok(())
    }
}

//! A stand-in plugin that exercises the plugin plumbing.

use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Treat every Bluetooth device as a match.
    pub all: bool,
}

//! The laptop backlight: read from sysfs, set through logind (no root needed).

use color_eyre::eyre::{Result, eyre};
use std::fs;
use std::path::Path;
use zbus::Connection;

const BACKLIGHTS: &str = "/sys/class/backlight";
/// Never go fully dark from the slider.
const MINIMUM: f32 = 0.01;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backlight {
    pub name: String,
    pub current: u32,
    pub max: u32,
}

impl Backlight {
    pub fn fraction(&self) -> f32 {
        fraction(self.current, self.max)
    }
}

#[allow(clippy::cast_precision_loss)] // backlight ranges are small
fn fraction(current: u32, max: u32) -> f32 {
    if max == 0 {
        return 0.0;
    }
    (current as f32 / max as f32).clamp(0.0, 1.0)
}

/// The raw value for a slider position, never below 1% of the range.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)] // clamped to 0..=max first
fn to_raw(fraction: f32, max: u32) -> u32 {
    let fraction = fraction.clamp(MINIMUM, 1.0);
    (fraction * max as f32).round() as u32
}

fn read_number(path: &Path) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// The first backlight, if the machine has one.
pub fn read() -> Option<Backlight> {
    let entry = fs::read_dir(BACKLIGHTS).ok()?.flatten().next()?;
    let path = entry.path();

    Some(Backlight {
        name: entry.file_name().to_string_lossy().into_owned(),
        current: read_number(&path.join("brightness"))?,
        max: read_number(&path.join("max_brightness"))?,
    })
}

/// Sets the backlight to `fraction` of its range.
pub async fn set(backlight: &Backlight, fraction: f32) -> Result<()> {
    let connection = Connection::system().await?;
    let value = to_raw(fraction, backlight.max);

    connection
        .call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1/session/auto",
            Some("org.freedesktop.login1.Session"),
            "SetBrightness",
            &("backlight", backlight.name.as_str(), value),
        )
        .await
        .map_err(|error| eyre!("couldn't set brightness: {error}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fraction_of_range() {
        assert!((fraction(250, 500) - 0.5).abs() < 1e-6);
        assert!(fraction(0, 0).abs() < 1e-6);
    }

    #[test]
    fn raw_is_clamped_and_never_dark() {
        assert_eq!(to_raw(0.5, 500), 250);
        assert_eq!(to_raw(2.0, 500), 500);
        assert_eq!(to_raw(0.0, 500), 5);
        assert_eq!(to_raw(-1.0, 500), 5);
    }
}

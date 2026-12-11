//! A stand-in plugin that exercises the plugin plumbing.

use crate::bluez;
use crate::plugins::Settings;
use crate::theme::{MONO_FONT, MUTED};
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled, div, px,
    rgb,
};
use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Treat every Bluetooth device as a match.
    pub all: bool,
}

/// What to show under `device`: its address and modalias, when it is
/// connected or `config.all` asks for every device.
fn line(device: &bluez::Device, config: &Config) -> Option<String> {
    if !device.connected && !config.all {
        return None;
    }
    let modalias = device.modalias.as_deref().unwrap_or("no modalias");
    Some(format!("{} · {modalias}", device.address))
}

/// The `bluetooth_device` hook: `line` as a quiet mono caption.
pub fn bluetooth_device(device: &bluez::Device, cx: &mut App) -> Option<AnyElement> {
    let text = line(device, &cx.global::<Settings>().example)?;
    Some(
        div()
            // Under the row's name: its 12px padding and 2px edge.
            .pl(px(14.))
            .pb(px(6.))
            .font_family(MONO_FONT)
            .text_size(px(11.))
            .text_color(rgb(MUTED))
            // Clicks here are not the row's.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(text)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(connected: bool) -> bluez::Device {
        bluez::Device {
            path: "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF".to_owned(),
            name: "Buds".to_owned(),
            connected,
            address: "AA:BB:CC:DD:EE:FF".to_owned(),
            modalias: Some("bluetooth:v004Cp2014d0100".to_owned()),
        }
    }

    #[test]
    fn connected_device_shows_its_identity() {
        assert_eq!(
            line(&device(true), &Config::default()).as_deref(),
            Some("AA:BB:CC:DD:EE:FF · bluetooth:v004Cp2014d0100")
        );
    }

    #[test]
    fn missing_modalias_is_said() {
        let device = bluez::Device {
            modalias: None,
            ..device(true)
        };
        assert_eq!(
            line(&device, &Config::default()).as_deref(),
            Some("AA:BB:CC:DD:EE:FF · no modalias")
        );
    }

    #[test]
    fn disconnected_device_is_skipped_unless_all() {
        let off = device(false);
        assert_eq!(line(&off, &Config::default()), None);
        assert!(line(&off, &Config { all: true }).is_some());
    }
}

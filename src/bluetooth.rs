use crate::bluez;
use crate::icon::{self, Icon};
use crate::theme::{EMPHASIS, MUTED};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb,
};

/// The value after `BT`: the device's name, a count for several, or `None`
/// (widget hidden) when nothing is connected.
fn bluetooth_value(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [name] => Some(name.clone()),
        several => Some(several.len().to_string()),
    }
}

pub struct BluetoothState {
    pub bluetooth: bluez::Bluetooth,
}

impl BluetoothState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded();

        cx.background_spawn(async move {
            if let Err(error) = bluez::watch_bluetooth(&sender).await {
                eprintln!("bluetooth updates stopped: {error}");
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            while let Some(bluetooth) = receiver.next().await {
                let updated = this.update(cx, |this, cx| {
                    this.bluetooth = bluetooth;
                    cx.notify();
                });

                if updated.is_err() {
                    return;
                }
            }

            let _ = this.update(cx, |this, cx| {
                this.bluetooth = bluez::Bluetooth::default();
                cx.notify();
            });
        })
        .detach();

        Self {
            bluetooth: bluez::Bluetooth::default(),
        }
    }
}

/// The bar's view of the shared bluetooth state.
pub struct Bluetooth {
    state: Entity<BluetoothState>,
}

impl Bluetooth {
    pub fn new(state: Entity<BluetoothState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { state }
    }

    pub fn is_visible(&self, cx: &gpui::App) -> bool {
        bluetooth_value(&self.state.read(cx).bluetooth.devices).is_some()
    }
}

impl Render for Bluetooth {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(value) = bluetooth_value(&self.state.read(cx).bluetooth.devices) else {
            return div();
        };

        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icon::paint(Icon::Bluetooth, MUTED))
            .child(
                div()
                    .max_w(px(160.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(rgb(EMPHASIS))
                    .child(value),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn nothing_connected_is_hidden() {
        assert_eq!(bluetooth_value(&[]), None);
    }

    #[test]
    fn one_device_shows_its_name() {
        assert_eq!(
            bluetooth_value(&names(&["MX Master 3S"])).as_deref(),
            Some("MX Master 3S")
        );
    }

    #[test]
    fn several_devices_show_a_count() {
        assert_eq!(
            bluetooth_value(&names(&["Keyboard", "MX Master 3S"])).as_deref(),
            Some("2")
        );
    }
}

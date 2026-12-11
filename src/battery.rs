use crate::icon::{self, Icon};
use crate::theme::{ACCENT, DANGER, EMPHASIS, MUTED};
use crate::upower::{self, State};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb,
};

/// The bar's battery icon, icon colour, and percentage.
fn battery_parts(battery: &upower::Battery) -> (Icon, u32, String) {
    let charging = matches!(battery.state, State::Charging | State::PendingCharge);
    let glyph = if charging {
        Icon::Charging
    } else {
        Icon::Battery
    };
    let colour = if charging {
        ACCENT
    } else if battery.percentage.is_finite() && battery.percentage <= 15.0 {
        DANGER
    } else {
        MUTED
    };

    // UPower can hand back a non-finite value; never show "NaN%".
    if !battery.percentage.is_finite() {
        return (glyph, colour, "--".to_owned());
    }

    (glyph, colour, format!("{:.0}%", battery.percentage))
}

pub struct BatteryState {
    /// `None` until `UPower` answers, when there is no battery, or after the
    /// D-Bus connection fails.
    pub battery: Option<upower::Battery>,
}

impl BatteryState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded();

        // zbus is async and drives its socket from its own helper thread, so
        // the watcher can run on GPUI's background executor without blocking.
        cx.background_spawn(async move {
            if let Err(error) = upower::watch_battery(&sender).await {
                eprintln!("battery updates stopped: {error}");
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            while let Some(battery) = receiver.next().await {
                let updated = this.update(cx, |this, cx| {
                    this.battery = battery;
                    cx.notify();
                });

                if updated.is_err() {
                    return;
                }
            }

            let _ = this.update(cx, |this, cx| {
                this.battery = None;
                cx.notify();
            });
        })
        .detach();

        Self { battery: None }
    }
}

/// The bar's view of the shared battery state.
pub struct Battery {
    state: Entity<BatteryState>,
}

impl Battery {
    pub fn new(state: Entity<BatteryState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { state }
    }
}

impl Render for Battery {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = div().flex().items_center().gap(px(8.));

        match &self.state.read(cx).battery {
            Some(battery) => {
                let (glyph, icon_colour, percent) = battery_parts(battery);
                row.child(icon::paint(glyph, icon_colour))
                    .child(div().text_color(rgb(EMPHASIS)).child(percent))
            }
            None => row
                .child(icon::paint(Icon::Battery, MUTED))
                .child(div().text_color(rgb(MUTED)).child("--")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(percentage: f64, state: State) -> upower::Battery {
        upower::Battery { percentage, state }
    }

    #[test]
    fn discharging_reads_bat() {
        assert_eq!(
            battery_parts(&battery(91.6, State::Discharging)),
            (Icon::Battery, MUTED, "92%".to_owned())
        );
    }

    #[test]
    fn low_battery_uses_danger() {
        assert_eq!(
            battery_parts(&battery(12.0, State::Discharging)),
            (Icon::Battery, DANGER, "12%".to_owned())
        );
    }

    #[test]
    fn charging_reads_chg() {
        assert_eq!(
            battery_parts(&battery(40.0, State::Charging)),
            (Icon::Charging, ACCENT, "40%".to_owned())
        );
        assert_eq!(
            battery_parts(&battery(40.0, State::PendingCharge)).0,
            Icon::Charging
        );
    }

    #[test]
    fn full_reads_bat() {
        assert_eq!(
            battery_parts(&battery(100.0, State::FullyCharged)),
            (Icon::Battery, MUTED, "100%".to_owned())
        );
    }

    #[test]
    fn non_finite_percentage_reads_dashes() {
        assert_eq!(
            battery_parts(&battery(f64::NAN, State::Discharging)),
            (Icon::Battery, MUTED, "--".to_owned())
        );
    }

    #[test]
    fn unknown_upower_state_is_unknown() {
        assert_eq!(State::from(42), State::Unknown);
    }
}

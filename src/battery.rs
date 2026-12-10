use crate::dither;
use crate::theme::{EMPHASIS, MUTED};
use crate::upower::{self, State};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb,
};

/// The bar's battery label and percentage, e.g. `("BAT", "91%")`.
fn battery_parts(battery: &upower::Battery) -> (&'static str, String) {
    let label = match battery.state {
        State::Charging | State::PendingCharge => "CHG",
        _ => "BAT",
    };

    // UPower can hand back a non-finite value; never show "NaN%".
    if !battery.percentage.is_finite() {
        return (label, "--".to_owned());
    }

    (label, format!("{:.0}%", battery.percentage))
}

/// How full the meter is, `0.0..=1.0`.
#[allow(clippy::cast_possible_truncation)] // a 0..=1 fraction fits an f32
fn fill(battery: &upower::Battery) -> f32 {
    (battery.percentage / 100.0).clamp(0.0, 1.0) as f32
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
        let label =
            |text: &'static str| div().text_color(rgb(MUTED)).text_size(px(11.)).child(text);

        match &self.state.read(cx).battery {
            Some(battery) => {
                let (name, percent) = battery_parts(battery);
                row.child(label(name))
                    .child(div().text_color(rgb(EMPHASIS)).child(percent))
                    .child(dither::meter(fill(battery)))
            }
            None => row
                .child(label("BAT"))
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
            ("BAT", "92%".to_owned())
        );
    }

    #[test]
    fn charging_reads_chg() {
        assert_eq!(
            battery_parts(&battery(40.0, State::Charging)),
            ("CHG", "40%".to_owned())
        );
        assert_eq!(battery_parts(&battery(40.0, State::PendingCharge)).0, "CHG");
    }

    #[test]
    fn full_reads_bat() {
        assert_eq!(
            battery_parts(&battery(100.0, State::FullyCharged)),
            ("BAT", "100%".to_owned())
        );
    }

    #[test]
    fn non_finite_percentage_reads_dashes() {
        assert_eq!(
            battery_parts(&battery(f64::NAN, State::Discharging)),
            ("BAT", "--".to_owned())
        );
    }

    #[test]
    fn fill_is_clamped() {
        assert!((fill(&battery(140.0, State::Charging)) - 1.0).abs() < f32::EPSILON);
        assert!(fill(&battery(-3.0, State::Unknown)).abs() < f32::EPSILON);
        assert!((fill(&battery(50.0, State::Discharging)) - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn unknown_upower_state_is_unknown() {
        assert_eq!(State::from(42), State::Unknown);
    }
}

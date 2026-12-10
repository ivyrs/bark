use crate::dither;
use crate::pulse::{self, Volume as Level};
use crate::theme::{EMPHASIS, MUTED};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb};
use std::thread;

/// The bar's volume label and value, e.g. `("VOL", "62")`.
fn volume_parts(volume: Level) -> (&'static str, String) {
    if volume.muted {
        ("VOL", "MUTE".to_owned())
    } else {
        ("VOL", volume.percent.to_string())
    }
}

/// How full the meter is, `0.0..=1.0`; empty while muted.
#[allow(clippy::cast_precision_loss)] // percentages are small
fn fill(volume: Level) -> f32 {
    if volume.muted {
        return 0.0;
    }

    (volume.percent as f32 / 100.0).clamp(0.0, 1.0)
}

pub struct VolumeState {
    /// `None` until the server answers, without a default sink, or after the
    /// connection fails.
    pub level: Option<Level>,
}

impl VolumeState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded();

        // The subscription socket blocks, so it gets its own thread.
        thread::spawn(move || {
            if let Err(error) = pulse::watch_volume(&sender) {
                eprintln!("volume updates stopped: {error}");
            }
        });

        cx.spawn(async move |this, cx| {
            while let Some(level) = receiver.next().await {
                let updated = this.update(cx, |this, cx| {
                    this.level = level;
                    cx.notify();
                });

                if updated.is_err() {
                    return;
                }
            }

            let _ = this.update(cx, |this, cx| {
                this.level = None;
                cx.notify();
            });
        })
        .detach();

        Self { level: None }
    }
}

/// The bar's view of the shared volume state.
pub struct Volume {
    state: Entity<VolumeState>,
}

impl Volume {
    pub fn new(state: Entity<VolumeState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { state }
    }
}

impl Render for Volume {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = div().flex().items_center().gap(px(8.));
        let label =
            |text: &'static str| div().text_color(rgb(MUTED)).text_size(px(11.)).child(text);

        match &self.state.read(cx).level {
            Some(level) => {
                let (name, value) = volume_parts(*level);
                let colour = if level.muted { MUTED } else { EMPHASIS };
                row.child(label(name))
                    .child(div().text_color(rgb(colour)).child(value))
                    .child(dither::meter(fill(*level)))
            }
            None => row
                .child(label("VOL"))
                .child(div().text_color(rgb(MUTED)).child("--")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(percent: u32, muted: bool) -> Level {
        Level { percent, muted }
    }

    #[test]
    fn muted_reads_mute() {
        assert_eq!(volume_parts(level(62, true)), ("VOL", "MUTE".to_owned()));
    }

    #[test]
    fn percent_reads_number() {
        assert_eq!(volume_parts(level(62, false)), ("VOL", "62".to_owned()));
    }

    #[test]
    fn fill_clamps_and_mutes() {
        assert!((fill(level(150, false)) - 1.0).abs() < f32::EPSILON);
        assert!((fill(level(50, false)) - 0.5).abs() < f32::EPSILON);
        assert!(fill(level(80, true)).abs() < f32::EPSILON);
    }
}

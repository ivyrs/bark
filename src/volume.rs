use crate::icon::{self, Icon};
use crate::pulse::{self, Volume as Level};
use crate::theme::{EMPHASIS, MUTED};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb};
use std::thread;
use std::time::Duration;

/// How long to wait before reconnecting to the sound server.
const RETRY: Duration = Duration::from_secs(3);

/// The icon for a volume level.
pub fn volume_icon(volume: Level) -> Icon {
    if volume.muted || volume.percent == 0 {
        Icon::VolumeMute
    } else if volume.percent < 50 {
        Icon::VolumeLow
    } else {
        Icon::VolumeHigh
    }
}

/// The bar's volume icon and value, e.g. `(Icon::VolumeHigh, "62%")`.
fn volume_parts(volume: Level) -> (Icon, String) {
    let glyph = volume_icon(volume);
    if volume.muted {
        (glyph, "Mute".to_owned())
    } else {
        (glyph, format!("{}%", volume.percent))
    }
}

pub struct VolumeState {
    /// `None` until the server answers, without a default sink, or after the
    /// connection fails.
    pub level: Option<Level>,
}

impl VolumeState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded();

        // The subscription socket blocks, so it gets its own thread. The
        // server may not be up yet at login, and restarting it drops the
        // connection, so keep reconnecting until the view is gone.
        thread::spawn(move || {
            let mut last_error = String::new();
            loop {
                let result = pulse::watch_volume(&sender);
                if sender.is_closed() {
                    return;
                }
                if let Err(error) = result {
                    let error = error.to_string();
                    if error != last_error {
                        eprintln!("volume updates stopped, retrying: {error}");
                        last_error = error;
                    }
                }
                if sender.unbounded_send(None).is_err() {
                    return;
                }
                thread::sleep(RETRY);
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

        match &self.state.read(cx).level {
            Some(level) => {
                let (glyph, value) = volume_parts(*level);
                let colour = if level.muted { MUTED } else { EMPHASIS };
                row.child(icon::paint(glyph, MUTED))
                    .child(div().text_color(rgb(colour)).child(value))
            }
            None => row
                .child(icon::paint(Icon::VolumeMute, MUTED))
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
        assert_eq!(
            volume_parts(level(62, true)),
            (Icon::VolumeMute, "Mute".to_owned())
        );
    }

    #[test]
    fn percent_reads_number() {
        assert_eq!(
            volume_parts(level(62, false)),
            (Icon::VolumeHigh, "62%".to_owned())
        );
        assert_eq!(
            volume_parts(level(25, false)),
            (Icon::VolumeLow, "25%".to_owned())
        );
    }
}

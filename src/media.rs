use crate::mpris::{self, Track};
use crate::theme::{BORDER, MUTED, TEXT};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{AppContext, Context, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb};

/// `Artist — Title`, or the title alone.
fn format_track(track: &Track) -> String {
    match &track.artist {
        Some(artist) => format!("{artist} — {}", track.title),
        None => track.title.clone(),
    }
}

pub struct Media {
    /// `None` when nothing is playing.
    track: Option<Track>,
}

impl Media {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded();

        // zbus drives its socket from its own helper thread, so the watcher
        // only awaits and can share GPUI's background executor.
        cx.background_spawn(async move {
            if let Err(error) = mpris::watch_media(&sender).await {
                eprintln!("media updates stopped: {error}");
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            while let Some(track) = receiver.next().await {
                let updated = this.update(cx, |this, cx| {
                    this.track = track;
                    cx.notify();
                });

                if updated.is_err() {
                    return;
                }
            }

            let _ = this.update(cx, |this, cx| {
                this.track = None;
                cx.notify();
            });
        })
        .detach();

        Self { track: None }
    }
}

impl Render for Media {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let Some(track) = &self.track else {
            return div();
        };

        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().text_color(rgb(BORDER)).child("/"))
            .child(div().text_color(rgb(MUTED)).child("♪"))
            .child(
                div()
                    .max_w(px(360.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(rgb(TEXT))
                    .child(format_track(track)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_artist_first() {
        let track = Track {
            artist: Some("Boards of Canada".to_owned()),
            title: "Roygbiv".to_owned(),
        };
        assert_eq!(format_track(&track), "Boards of Canada — Roygbiv");
    }

    #[test]
    fn formats_title_alone() {
        let track = Track {
            artist: None,
            title: "Roygbiv".to_owned(),
        };
        assert_eq!(format_track(&track), "Roygbiv");
    }
}

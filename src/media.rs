use crate::Settings;
use crate::mpris::{self, Playing, Status, Track};
use crate::theme::{HAIRLINE, MUTED, TEXT};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb,
};

/// The bar's track: the first playing one whose player isn't ignored.
fn choose<'a>(playing: &'a [Playing], ignore: &[String]) -> Option<&'a Track> {
    playing
        .iter()
        .find(|entry| entry.status == Status::Playing && !mpris::is_ignored(&entry.player, ignore))
        .map(|entry| &entry.track)
}

/// The panel's player: a playing one, else a paused one to resume.
pub fn for_panel<'a>(players: &'a [Playing], ignore: &[String]) -> Option<&'a Playing> {
    let visible = || {
        players
            .iter()
            .filter(|p| !mpris::is_ignored(&p.player, ignore))
    };
    visible()
        .find(|p| p.status == Status::Playing)
        .or_else(|| visible().find(|p| p.status == Status::Paused))
}

/// `Artist — Title`, or the title alone.
fn format_track(track: &Track) -> String {
    match &track.artist {
        Some(artist) => format!("{artist} — {}", track.title),
        None => track.title.clone(),
    }
}

pub struct MediaState {
    pub playing: Vec<Playing>,
}

impl MediaState {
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
            while let Some(playing) = receiver.next().await {
                let updated = this.update(cx, |this, cx| {
                    this.playing = playing;
                    cx.notify();
                });

                if updated.is_err() {
                    return;
                }
            }

            let _ = this.update(cx, |this, cx| {
                this.playing.clear();
                cx.notify();
            });
        })
        .detach();

        Self {
            playing: Vec::new(),
        }
    }
}

/// The bar's view of the shared media state.
pub struct Media {
    state: Entity<MediaState>,
}

impl Media {
    pub fn new(state: Entity<MediaState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { state }
    }

    pub fn is_visible(&self, cx: &gpui::App) -> bool {
        choose(
            &self.state.read(cx).playing,
            &cx.global::<Settings>().0.media.ignore,
        )
        .is_some()
    }
}

impl Render for Media {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(track) = choose(
            &self.state.read(cx).playing,
            &cx.global::<Settings>().0.media.ignore,
        ) else {
            return div();
        };

        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().text_color(rgb(HAIRLINE)).child("/"))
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
            art: None,
        };
        assert_eq!(format_track(&track), "Boards of Canada — Roygbiv");
    }

    fn entry(player: &str, status: Status, title: &str) -> Playing {
        Playing {
            player: format!("org.mpris.MediaPlayer2.{player}"),
            status,
            track: Track {
                artist: None,
                title: title.to_owned(),
                art: None,
            },
        }
    }

    fn playing(player: &str, title: &str) -> Playing {
        entry(player, Status::Playing, title)
    }

    #[test]
    fn bar_ignores_paused_players() {
        let all = vec![entry("lark", Status::Paused, "song")];
        assert_eq!(choose(&all, &[]), None);
    }

    #[test]
    fn panel_prefers_playing_then_paused() {
        let all = vec![
            entry("feishin", Status::Paused, "paused song"),
            entry("lark", Status::Playing, "playing song"),
        ];
        let title = |p: Option<&Playing>| p.map(|p| p.track.title.clone());
        assert_eq!(title(for_panel(&all, &[])), Some("playing song".to_owned()));
        assert_eq!(
            title(for_panel(&all[..1], &[])),
            Some("paused song".to_owned())
        );
        let ignore = vec!["feishin".to_owned()];
        assert_eq!(title(for_panel(&all[..1], &ignore)), None);
    }

    #[test]
    fn chooses_first_not_ignored() {
        let all = vec![
            playing("firefox.instance_1", "video"),
            playing("lark", "song"),
        ];
        let ignore = vec!["firefox".to_owned()];
        assert_eq!(
            choose(&all, &ignore).map(|t| t.title.as_str()),
            Some("song")
        );
        assert_eq!(choose(&all, &[]).map(|t| t.title.as_str()), Some("video"));
        assert_eq!(choose(&all[..1], &ignore), None);
    }

    #[test]
    fn formats_title_alone() {
        let track = Track {
            artist: None,
            title: "Roygbiv".to_owned(),
            art: None,
        };
        assert_eq!(format_track(&track), "Roygbiv");
    }
}

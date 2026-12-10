//! What is playing, from MPRIS media players on the session bus.

use color_eyre::eyre::{Result, eyre};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedSender;
use futures::stream;
use std::collections::HashMap;
use zbus::fdo::DBusProxy;
use zbus::message::Type;
use zbus::proxy::CacheProperties;
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant, proxy};

const PREFIX: &str = "org.mpris.MediaPlayer2.";

#[proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_path = "/org/mpris/MediaPlayer2"
)]
trait Player {
    #[zbus(property)]
    fn playback_status(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn metadata(&self) -> zbus::Result<HashMap<String, OwnedVariant>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub artist: Option<String>,
    pub title: String,
}

/// A playing track and the player's bus name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playing {
    pub player: String,
    pub track: Track,
}

/// `playerctld` only mirrors other players, so it never counts; the rest are
/// ignored when their bus name contains a configured entry.
pub fn is_ignored(bus_name: &str, ignore: &[String]) -> bool {
    let player = bus_name.strip_prefix(PREFIX).unwrap_or(bus_name);
    player == "playerctld" || ignore.iter().any(|entry| player.contains(entry.as_str()))
}

/// A track from MPRIS metadata; `None` without a usable title.
fn track(title: Option<String>, artists: &[String]) -> Option<Track> {
    let title = title.filter(|title| !title.trim().is_empty())?;
    let artist = (!artists.is_empty()).then(|| artists.join(", "));
    Some(Track { artist, title })
}

fn read_track(metadata: &HashMap<String, OwnedVariant>) -> Option<Track> {
    let title = metadata
        .get("xesam:title")
        .and_then(|value| String::try_from(value.clone()).ok());
    let artists = metadata
        .get("xesam:artist")
        .and_then(|value| Vec::<String>::try_from(value.clone()).ok())
        .unwrap_or_default();

    track(title, &artists)
}

/// The track of one player, if that player is playing.
async fn playing_track(connection: &Connection, name: &str) -> Result<Option<Track>> {
    let player = PlayerProxy::builder(connection)
        .destination(name.to_owned())
        .cache_properties(CacheProperties::No)
        .build()
        .await?;

    if player.playback_status().await? != "Playing" {
        return Ok(None);
    }

    Ok(read_track(&player.metadata().await?))
}

/// Every player that is playing, with its bus name, sorted by name.
async fn now_playing(connection: &Connection, bus: &DBusProxy<'_>) -> Result<Vec<Playing>> {
    let mut playing = Vec::new();

    for name in bus.list_names().await? {
        let name = name.as_str();
        if !name.starts_with(PREFIX) {
            continue;
        }

        // A player that doesn't answer is skipped; the others still count.
        if let Ok(Some(track)) = playing_track(connection, name).await {
            playing.push(Playing {
                player: name.to_owned(),
                track,
            });
        }
    }

    playing.sort_by(|a, b| a.player.cmp(&b.player));
    Ok(playing)
}

/// Sends every playing track now and after every change.
pub async fn watch_media(sender: &UnboundedSender<Vec<Playing>>) -> Result<()> {
    let connection = Connection::session().await?;
    let bus = DBusProxy::new(&connection).await?;

    // Players announce changes with PropertiesChanged on their object, and
    // appear or vanish through NameOwnerChanged.
    let properties = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .path("/org/mpris/MediaPlayer2")
        .build()?;
    let owners = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg0ns("org.mpris.MediaPlayer2")
        .build()?;

    let properties = MessageStream::for_match_rule(properties, &connection, None).await?;
    let owners = MessageStream::for_match_rule(owners, &connection, None).await?;
    let mut changes = stream::select(properties, owners);

    let mut last = now_playing(&connection, &bus).await?;
    send(sender, last.clone())?;

    while changes.next().await.is_some() {
        let current = now_playing(&connection, &bus).await?;
        if current != last {
            last = current;
            send(sender, last.clone())?;
        }
    }

    Err(eyre!("the session bus stopped sending media changes"))
}

fn send(sender: &UnboundedSender<Vec<Playing>>, playing: Vec<Playing>) -> Result<()> {
    sender
        .unbounded_send(playing)
        .map_err(|_| eyre!("media receiver disconnected"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ignore(list: &[&str]) -> Vec<String> {
        list.iter().map(|&s| s.to_owned()).collect()
    }

    #[test]
    fn configured_players_are_ignored() {
        let ignore = ignore(&["firefox"]);
        assert!(is_ignored(
            "org.mpris.MediaPlayer2.firefox.instance_1_42",
            &ignore
        ));
        assert!(!is_ignored("org.mpris.MediaPlayer2.lark", &ignore));
        assert!(!is_ignored(
            "org.mpris.MediaPlayer2.chromium.instance3268",
            &ignore
        ));
    }

    #[test]
    fn playerctld_is_always_ignored() {
        assert!(is_ignored("org.mpris.MediaPlayer2.playerctld", &[]));
    }

    #[test]
    fn empty_title_is_nothing() {
        assert_eq!(track(Some(String::new()), &["A".to_owned()]), None);
        assert_eq!(track(None, &["A".to_owned()]), None);
    }

    #[test]
    fn joins_artists() {
        let track = track(
            Some("Roygbiv".to_owned()),
            &["A".to_owned(), "B".to_owned()],
        );
        assert_eq!(track.and_then(|t| t.artist).as_deref(), Some("A, B"));
    }

    #[test]
    fn no_artists_is_none() {
        let track = track(Some("Roygbiv".to_owned()), &[]);
        assert_eq!(track.map(|t| t.artist), Some(None));
    }
}

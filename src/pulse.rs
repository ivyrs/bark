//! The default sink's volume over the `PulseAudio` protocol (pipewire-pulse
//! serves it on `PipeWire` systems).

use color_eyre::eyre::{Result, eyre};
use futures::channel::mpsc::UnboundedSender;
use futures::executor::block_on;
use pulseaudio::protocol::{
    self, AuthParams, AuthReply, Command, Props, PulseError, SetClientNameReply,
    SubscriptionEventFacility, SubscriptionMask,
};
use pulseaudio::{Client, ClientError};
use std::ffi::CString;
use std::io::BufReader;
use std::os::unix::net::UnixStream;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    /// Can exceed 100 when the sink is boosted.
    pub percent: u32,
    pub muted: bool,
}

/// The raw volume for a percentage of `Volume::NORM`.
fn percent_to_raw(percent: u32) -> u32 {
    let raw = u64::from(protocol::Volume::NORM.as_u32()) * u64::from(percent) / 100;
    u32::try_from(raw).unwrap_or(u32::MAX)
}

/// Mean channel volume as a percentage of `Volume::NORM`, rounded.
fn percent(volumes: &[protocol::Volume]) -> u32 {
    let channels = u64::try_from(volumes.len()).unwrap_or(u64::MAX);
    if channels == 0 {
        return 0;
    }

    let total: u64 = volumes
        .iter()
        .map(|volume| u64::from(volume.as_u32()))
        .sum();
    let norm = u64::from(protocol::Volume::NORM.as_u32()) * channels;

    // Rounded integer division: (total * 100 / norm), to the nearest.
    u32::try_from((total * 100 + norm / 2) / norm).unwrap_or(u32::MAX)
}

/// The default sink's volume, or `None` when there is no default sink.
fn current(client: &Client) -> Result<Option<Volume>> {
    block_on(async {
        let server = client.server_info().await?;
        let Some(name) = server.default_sink_name else {
            return Ok(None);
        };

        let sink = match client.sink_info_by_name(name).await {
            Ok(sink) => sink,
            // The default can name a sink that doesn't exist (yet): at login,
            // before the session manager has set up the devices.
            Err(ClientError::ServerError(PulseError::NoEntity)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        Ok(Some(Volume {
            percent: percent(sink.cvolume.channels()),
            muted: sink.muted,
        }))
    })
}

/// Sets every channel of the default sink to `percent`. Blocks briefly.
pub fn set_volume(percent: u32) -> Result<()> {
    let (mut socket, version) = connect()?;

    protocol::write_command_message(socket.get_mut(), 2, &Command::GetServerInfo, version)?;
    let (_, server) = protocol::read_reply_message::<protocol::ServerInfo>(&mut socket, version)?;
    let name = server
        .default_sink_name
        .ok_or_else(|| eyre!("there is no default sink"))?;

    protocol::write_command_message(
        socket.get_mut(),
        3,
        &Command::GetSinkInfo(protocol::GetSinkInfo {
            index: None,
            name: Some(name.clone()),
        }),
        version,
    )?;
    let (_, sink) = protocol::read_reply_message::<protocol::SinkInfo>(&mut socket, version)?;

    let mut volume = protocol::ChannelVolume::empty();
    let level = protocol::Volume::from_u32_clamped(percent_to_raw(percent));
    for _ in sink.cvolume.channels() {
        volume.push(level);
    }

    protocol::write_command_message(
        socket.get_mut(),
        4,
        &Command::SetSinkVolume(protocol::SetDeviceVolumeParams {
            device_index: None,
            device_name: Some(name),
            volume,
        }),
        version,
    )?;
    protocol::read_ack_message(&mut socket)?;
    Ok(())
}

/// Opens a second connection that only receives sink and server events.
fn subscribe() -> Result<(BufReader<UnixStream>, u16)> {
    let (mut socket, version) = connect()?;

    protocol::write_command_message(
        socket.get_mut(),
        2,
        &Command::Subscribe(SubscriptionMask::SINK | SubscriptionMask::SERVER),
        version,
    )?;
    protocol::read_ack_message(&mut socket)?;

    Ok((socket, version))
}

/// Connects and authenticates to the server.
fn connect() -> Result<(BufReader<UnixStream>, u16)> {
    let path = pulseaudio::socket_path_from_env().ok_or_else(|| eyre!("PulseAudio not found"))?;
    let mut socket = BufReader::new(UnixStream::connect(path)?);
    let cookie = pulseaudio::cookie_path_from_env()
        .and_then(|path| std::fs::read(path).ok())
        .unwrap_or_default();

    let auth = AuthParams {
        version: protocol::MAX_VERSION,
        supports_shm: false,
        supports_memfd: false,
        cookie,
    };
    protocol::write_command_message(
        socket.get_mut(),
        0,
        &Command::Auth(auth),
        protocol::MAX_VERSION,
    )?;
    let (_, reply) = protocol::read_reply_message::<AuthReply>(&mut socket, protocol::MAX_VERSION)?;
    let version = protocol::MAX_VERSION.min(reply.version);

    let mut props = Props::new();
    props.set(protocol::Prop::ApplicationName, CString::from(c"bark"));
    protocol::write_command_message(socket.get_mut(), 1, &Command::SetClientName(props), version)?;
    protocol::read_reply_message::<SetClientNameReply>(&mut socket, version)?;

    Ok((socket, version))
}

/// Sends the default sink's volume now and after every change. Blocks; run it
/// on its own thread.
pub fn watch_volume(sender: &UnboundedSender<Option<Volume>>) -> Result<()> {
    let client = Client::from_env(c"bark")?;
    let (mut events, version) = subscribe()?;

    let mut last = current(&client)?;
    send(sender, last)?;

    loop {
        let (_, command) = protocol::read_command_message(&mut events, version)?;

        let Command::SubscribeEvent(event) = command else {
            continue;
        };

        // Volume and mute live on sinks; the default sink is server state.
        if !matches!(
            event.event_facility,
            SubscriptionEventFacility::Sink | SubscriptionEventFacility::Server
        ) {
            continue;
        }

        let volume = current(&client)?;
        if volume != last {
            last = volume;
            send(sender, volume)?;
        }
    }
}

fn send(sender: &UnboundedSender<Option<Volume>>, volume: Option<Volume>) -> Result<()> {
    sender
        .unbounded_send(volume)
        .map_err(|_| eyre!("volume receiver disconnected"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pulseaudio::protocol::Volume as Raw;

    #[test]
    fn percent_to_raw_round_trips() {
        assert_eq!(percent_to_raw(100), Raw::NORM.as_u32());
        assert_eq!(percent_to_raw(0), 0);
        let raw = Raw::from_u32_clamped(percent_to_raw(62));
        assert_eq!(percent(&[raw]), 62);
    }

    #[test]
    fn full_scale_is_100() {
        assert_eq!(percent(&[Raw::NORM, Raw::NORM]), 100);
    }

    #[test]
    fn averages_channels() {
        assert_eq!(percent(&[Raw::NORM, Raw::MUTED]), 50);
    }

    #[test]
    fn no_channels_is_zero() {
        assert_eq!(percent(&[]), 0);
    }

    #[test]
    fn boost_above_100_is_kept() {
        let boosted = Raw::from_u32_clamped(Raw::NORM.as_u32() * 3 / 2);
        assert_eq!(percent(&[boosted, boosted]), 150);
    }
}

use color_eyre::eyre::{Result, eyre};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedSender;
use futures::stream;
use zbus::{Connection, proxy};

/// `UPower`'s `DisplayDevice` is a composite of every system battery: the one
/// a desktop bar is meant to show.
#[proxy(
    interface = "org.freedesktop.UPower.Device",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower/devices/DisplayDevice"
)]
trait Device {
    #[zbus(property)]
    fn is_present(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn percentage(&self) -> zbus::Result<f64>;

    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Unknown,
    Charging,
    Discharging,
    Empty,
    FullyCharged,
    PendingCharge,
    PendingDischarge,
}

impl From<u32> for State {
    fn from(value: u32) -> Self {
        match value {
            1 => Self::Charging,
            2 => Self::Discharging,
            3 => Self::Empty,
            4 => Self::FullyCharged,
            5 => Self::PendingCharge,
            6 => Self::PendingDischarge,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    pub percentage: f64,
    pub state: State,
}

async fn read(device: &DeviceProxy<'_>) -> Result<Option<Battery>> {
    if !device.is_present().await? {
        return Ok(None);
    }

    Ok(Some(Battery {
        percentage: device.percentage().await?,
        state: device.state().await?.into(),
    }))
}

/// Sends the battery (`None` when there is none) now and on every change.
pub async fn watch_battery(sender: &UnboundedSender<Option<Battery>>) -> Result<()> {
    let connection = Connection::system().await?;
    let device = DeviceProxy::new(&connection).await?;

    // Each stream yields the current value first, then one item per change.
    // The values themselves are re-read from the proxy's cache in `read`.
    let present = device.receive_is_present_changed().await.map(|_| ());
    let percentage = device.receive_percentage_changed().await.map(|_| ());
    let state = device.receive_state_changed().await.map(|_| ());
    let mut changes = stream::select(present, stream::select(percentage, state));

    while changes.next().await.is_some() {
        sender
            .unbounded_send(read(&device).await?)
            .map_err(|_| eyre!("battery receiver disconnected"))?;
    }

    Err(eyre!("UPower stopped sending battery changes"))
}

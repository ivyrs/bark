//! Connected bluetooth devices from `BlueZ`.

use color_eyre::eyre::{Result, eyre};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedSender;
use futures::stream;
use zbus::fdo::{ManagedObjects, ObjectManagerProxy};
use zbus::message::Type;
use zbus::{Connection, MatchRule, MessageStream};

const SERVICE: &str = "org.bluez";
const DEVICE: &str = "org.bluez.Device1";
const ADAPTER: &str = "org.bluez.Adapter1";

/// What the bar and panel show about bluetooth.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bluetooth {
    /// `None` without an adapter.
    pub powered: Option<bool>,
    /// Aliases of the connected devices, sorted.
    pub devices: Vec<String>,
}

/// The first adapter's object path and whether it is powered.
fn adapter(objects: &ManagedObjects) -> Option<(String, bool)> {
    objects.iter().find_map(|(path, interfaces)| {
        let (_, adapter) = interfaces
            .iter()
            .find(|(name, _)| name.as_str() == ADAPTER)?;
        let powered = adapter
            .get("Powered")
            .and_then(|value| bool::try_from(value.clone()).ok())
            .unwrap_or(false);
        Some((path.to_string(), powered))
    })
}

fn state(objects: &ManagedObjects) -> Bluetooth {
    Bluetooth {
        powered: adapter(objects).map(|(_, powered)| powered),
        devices: connected(objects),
    }
}

/// Powers the first adapter on or off.
pub async fn set_powered(on: bool) -> Result<()> {
    let connection = Connection::system().await?;
    let manager = ObjectManagerProxy::builder(&connection)
        .destination(SERVICE)
        .path("/")
        .build()
        .await?;
    let (path, _) = adapter(&manager.get_managed_objects().await?)
        .ok_or_else(|| eyre!("no bluetooth adapter"))?;

    connection
        .call_method(
            Some(SERVICE),
            path.as_str(),
            Some("org.freedesktop.DBus.Properties"),
            "Set",
            &(ADAPTER, "Powered", zbus::Variant::from(on)),
        )
        .await?;
    Ok(())
}

/// Aliases of the connected devices, sorted.
fn connected(objects: &ManagedObjects) -> Vec<String> {
    let mut names: Vec<String> = objects
        .values()
        .filter_map(|interfaces| {
            let (_, device) = interfaces
                .iter()
                .find(|(name, _)| name.as_str() == DEVICE)?;

            let is_connected = device
                .get("Connected")
                .and_then(|value| bool::try_from(value.clone()).ok())
                .unwrap_or(false);
            if !is_connected {
                return None;
            }

            ["Alias", "Name", "Address"].iter().find_map(|key| {
                device
                    .get(*key)
                    .and_then(|value| String::try_from(value.clone()).ok())
            })
        })
        .collect();

    names.sort();
    names
}

/// Sends the connected devices now and after every change `BlueZ` announces.
pub async fn watch_bluetooth(sender: &UnboundedSender<Bluetooth>) -> Result<()> {
    let connection = Connection::system().await?;
    let manager = ObjectManagerProxy::builder(&connection)
        .destination(SERVICE)
        .path("/")
        .build()
        .await?;

    let properties = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(SERVICE)
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .build()?;
    let objects = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(SERVICE)
        .interface("org.freedesktop.DBus.ObjectManager")
        .build()?;

    let properties = MessageStream::for_match_rule(properties, &connection, None).await?;
    let objects = MessageStream::for_match_rule(objects, &connection, None).await?;
    let mut changes = stream::select(properties, objects);

    let mut last = state(&manager.get_managed_objects().await?);
    send(sender, last.clone())?;

    while changes.next().await.is_some() {
        let Ok(objects) = manager.get_managed_objects().await else {
            continue;
        };

        let current = state(&objects);
        if current != last {
            last = current;
            send(sender, last.clone())?;
        }
    }

    Err(eyre!("BlueZ stopped sending changes"))
}

fn send(sender: &UnboundedSender<Bluetooth>, bluetooth: Bluetooth) -> Result<()> {
    sender
        .unbounded_send(bluetooth)
        .map_err(|_| eyre!("bluetooth receiver disconnected"))
}

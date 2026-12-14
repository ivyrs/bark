//! Connected bluetooth devices from `BlueZ`.

use color_eyre::eyre::{Result, eyre};
use futures::channel::mpsc::UnboundedSender;
use futures::{FutureExt, StreamExt, stream};
use std::collections::HashMap;
use zbus::fdo::{ManagedObjects, ObjectManagerProxy};
use zbus::message::Type;
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant};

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
    /// Paired devices: connected first, then by name.
    pub paired: Vec<Device>,
}

/// A paired device the panel can connect or disconnect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// Its object path, for [`set_connected`].
    pub path: String,
    pub name: String,
    pub connected: bool,
    /// `BlueZ`'s `Address`, like `AA:BB:CC:DD:EE:FF`.
    pub address: String,
    /// `BlueZ`'s `Modalias`, like `bluetooth:v004Cp2014d0100`: vendor,
    /// product and version, for recognising a kind of device.
    pub modalias: Option<String>,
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
        paired: paired(objects),
    }
}

fn flag(properties: &HashMap<String, OwnedVariant>, key: &str) -> bool {
    properties
        .get(key)
        .and_then(|value| bool::try_from(value.clone()).ok())
        .unwrap_or(false)
}

fn paired(objects: &ManagedObjects) -> Vec<Device> {
    let mut devices: Vec<Device> = objects
        .iter()
        .filter_map(|(path, interfaces)| {
            let (_, device) = interfaces
                .iter()
                .find(|(name, _)| name.as_str() == DEVICE)?;
            if !flag(device, "Paired") {
                return None;
            }

            let text = |key: &str| {
                device
                    .get(key)
                    .and_then(|value| String::try_from(value.clone()).ok())
            };
            let address = text("Address")?;
            let name = ["Alias", "Name"]
                .iter()
                .find_map(|key| text(key))
                .unwrap_or_else(|| address.clone());
            Some(Device {
                path: path.to_string(),
                name,
                connected: flag(device, "Connected"),
                address,
                modalias: text("Modalias"),
            })
        })
        .collect();

    sort_devices(&mut devices);
    devices
}

fn sort_devices(devices: &mut [Device]) {
    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// Connects or disconnects a paired device. `BlueZ` answers once the
/// connection is up or has failed, which can take several seconds.
pub async fn set_connected(path: &str, connect: bool) -> Result<()> {
    let connection = Connection::system().await?;
    connection
        .call_method(
            Some(SERVICE),
            path,
            Some(DEVICE),
            if connect { "Connect" } else { "Disconnect" },
            &(),
        )
        .await?;
    Ok(())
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

fn watch_rules() -> Result<Vec<MatchRule<'static>>> {
    let device_properties = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(SERVICE)
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .arg(0, DEVICE)
        .build()?;
    let adapter_properties = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(SERVICE)
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .arg(0, ADAPTER)
        .build()?;
    let objects = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(SERVICE)
        .interface("org.freedesktop.DBus.ObjectManager")
        .build()?;

    Ok(vec![device_properties, adapter_properties, objects])
}

/// Waits for a signal and drains any others already queued.
/// Returns `Some(true)` if the stream closed while draining, `None` if it was already closed.
async fn next_batch<S: StreamExt + Unpin>(stream: &mut S) -> Option<bool> {
    stream.next().await?;
    let mut closed = false;
    while let Some(item) = stream.next().now_or_never() {
        if item.is_none() {
            closed = true;
            break;
        }
    }
    Some(closed)
}

/// Sends the connected devices now and after every change `BlueZ` announces.
pub async fn watch_bluetooth(sender: &UnboundedSender<Bluetooth>) -> Result<()> {
    // Keep signal streams and method calls on separate connections so a burst
    // filling the stream queue cannot stall the socket reader and deadlock
    // replies to `get_managed_objects()`.
    let signals = Connection::system().await?;
    let queries = Connection::system().await?;
    let manager = ObjectManagerProxy::builder(&queries)
        .destination(SERVICE)
        .path("/")
        .build()
        .await?;

    let rules = watch_rules()?;
    let mut streams = Vec::with_capacity(rules.len());
    for rule in rules {
        streams.push(MessageStream::for_match_rule(rule, &signals, None).await?);
    }
    let mut changes = stream::select_all(streams);

    let mut last = state(&manager.get_managed_objects().await?);
    send(sender, last.clone())?;

    while let Some(closed) = next_batch(&mut changes).await {
        if let Ok(objects) = manager.get_managed_objects().await {
            let current = state(&objects);
            if current != last {
                last = current;
                send(sender, last.clone())?;
            }
        }

        if closed {
            break;
        }
    }

    Err(eyre!("BlueZ stopped sending changes"))
}

fn send(sender: &UnboundedSender<Bluetooth>, bluetooth: Bluetooth) -> Result<()> {
    sender
        .unbounded_send(bluetooth)
        .map_err(|_| eyre!("bluetooth receiver disconnected"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, connected: bool) -> Device {
        Device {
            path: format!("/org/bluez/hci0/{name}"),
            name: name.to_owned(),
            connected,
            address: "AA:BB:CC:DD:EE:FF".to_owned(),
            modalias: None,
        }
    }

    fn string(value: &str) -> OwnedVariant {
        OwnedVariant::from(zbus::Str::from(value.to_owned()))
    }

    fn boolean(value: bool) -> OwnedVariant {
        OwnedVariant::from(value)
    }

    /// One `Device1` object per entry, as `GetManagedObjects` returns them.
    fn objects(devices: &[(&str, &[(&str, OwnedVariant)])]) -> ManagedObjects {
        devices
            .iter()
            .map(|(name, properties)| {
                let path = format!("/org/bluez/hci0/{name}");
                let properties: HashMap<String, OwnedVariant> = properties
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), value.clone()))
                    .collect();
                let interfaces = HashMap::from([(
                    zbus::names::InterfaceName::from_static_str_unchecked(DEVICE).into(),
                    properties,
                )]);
                (
                    zbus::ObjectPath::from_string_unchecked(path).into(),
                    interfaces,
                )
            })
            .collect()
    }

    #[test]
    fn paired_devices_carry_address_and_modalias() {
        let fixture = objects(&[(
            "buds",
            &[
                ("Paired", boolean(true)),
                ("Connected", boolean(true)),
                ("Alias", string("Buds")),
                ("Address", string("AA:BB:CC:DD:EE:FF")),
                ("Modalias", string("bluetooth:v004Cp2014d0100")),
            ],
        )]);
        let devices = paired(&fixture);
        assert_eq!(devices[0].address, "AA:BB:CC:DD:EE:FF");
        assert_eq!(
            devices[0].modalias.as_deref(),
            Some("bluetooth:v004Cp2014d0100")
        );
    }

    #[test]
    fn missing_modalias_is_none() {
        let fixture = objects(&[(
            "mouse",
            &[
                ("Paired", boolean(true)),
                ("Alias", string("Mouse")),
                ("Address", string("11:22:33:44:55:66")),
            ],
        )]);
        assert_eq!(paired(&fixture)[0].modalias, None);
    }

    #[test]
    fn device_without_address_is_skipped() {
        let fixture = objects(&[(
            "odd",
            &[("Paired", boolean(true)), ("Alias", string("Odd"))],
        )]);
        assert_eq!(paired(&fixture).len(), 0);
    }

    #[test]
    fn connected_devices_come_first_then_by_name() {
        let mut devices = vec![
            device("zebra", false),
            device("Mouse", true),
            device("apple", false),
        ];
        sort_devices(&mut devices);
        let names: Vec<&str> = devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Mouse", "apple", "zebra"]);
    }

    #[test]
    fn watch_rules_filter_properties_changed_to_device_and_adapter() {
        let rules: Vec<String> = watch_rules()
            .expect("valid rules")
            .into_iter()
            .map(|r| r.to_string())
            .collect();

        assert_eq!(rules.len(), 3);
        assert!(
            rules[0].contains("arg0='org.bluez.Device1'"),
            "unexpected device rule: {}",
            rules[0]
        );
        assert!(
            rules[1].contains("arg0='org.bluez.Adapter1'"),
            "unexpected adapter rule: {}",
            rules[1]
        );
        assert!(
            rules[2].contains("interface='org.freedesktop.DBus.ObjectManager'"),
            "unexpected object manager rule: {}",
            rules[2]
        );
    }

    #[test]
    fn next_batch_coalesces_queued_signals_and_reports_close() {
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        for i in 0..100 {
            tx.unbounded_send(i).expect("send succeeds");
        }

        let closed = futures::executor::block_on(next_batch(&mut rx));
        assert_eq!(closed, Some(false));
        assert!(rx.next().now_or_never().is_none(), "queue should be empty");

        tx.unbounded_send(101).expect("send succeeds");
        drop(tx);

        let closed = futures::executor::block_on(next_batch(&mut rx));
        assert_eq!(closed, Some(true));
        assert_eq!(futures::executor::block_on(next_batch(&mut rx)), None);
    }
}

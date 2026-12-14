//! The primary network connection and VPN state from `NetworkManager`.

use color_eyre::eyre::{Result, eyre};
use futures::channel::mpsc::UnboundedSender;
use futures::{FutureExt, StreamExt, stream};
use std::collections::HashMap;
use zbus::message::Type;
use zbus::proxy::CacheProperties;
use zbus::{
    Connection, MatchRule, MessageStream, ObjectPath, OwnedObjectPath, OwnedVariant, Variant, proxy,
};

const SERVICE: &str = "org.freedesktop.NetworkManager";
const WIFI: &str = "802-11-wireless";
const ETHERNET: &str = "802-3-ethernet";
/// `NM_DEVICE_TYPE_WIFI`.
const WIFI_DEVICE: u32 = 2;

#[proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait NetworkManager {
    #[zbus(property)]
    fn primary_connection(&self) -> zbus::Result<OwnedObjectPath>;

    #[zbus(property)]
    fn active_connections(&self) -> zbus::Result<Vec<OwnedObjectPath>>;

    #[zbus(property)]
    fn wireless_enabled(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn set_wireless_enabled(&self, enabled: bool) -> zbus::Result<()>;

    fn get_devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;

    fn activate_connection(
        &self,
        connection: &ObjectPath<'_>,
        device: &ObjectPath<'_>,
        specific_object: &ObjectPath<'_>,
    ) -> zbus::Result<OwnedObjectPath>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.Settings",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/Settings"
)]
trait Settings {
    fn list_connections(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.Settings.Connection",
    default_service = "org.freedesktop.NetworkManager"
)]
trait SavedConnection {
    fn get_settings(&self) -> zbus::Result<HashMap<String, HashMap<String, OwnedVariant>>>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.Device",
    default_service = "org.freedesktop.NetworkManager"
)]
trait Device {
    #[zbus(property)]
    fn device_type(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn active_connection(&self) -> zbus::Result<OwnedObjectPath>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.Connection.Active",
    default_service = "org.freedesktop.NetworkManager"
)]
trait ActiveConnection {
    #[zbus(property)]
    fn id(&self) -> zbus::Result<String>;

    #[zbus(property, name = "Type")]
    fn kind(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn vpn(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;

    /// The saved connection this activates.
    #[zbus(property)]
    fn connection(&self) -> zbus::Result<OwnedObjectPath>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.Device.Wireless",
    default_service = "org.freedesktop.NetworkManager"
)]
trait Wireless {
    #[zbus(property)]
    fn active_access_point(&self) -> zbus::Result<OwnedObjectPath>;

    fn get_all_access_points(&self) -> zbus::Result<Vec<OwnedObjectPath>>;

    fn request_scan(&self, options: HashMap<&str, Variant<'_>>) -> zbus::Result<()>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.AccessPoint",
    default_service = "org.freedesktop.NetworkManager"
)]
trait AccessPoint {
    #[zbus(property)]
    fn strength(&self) -> zbus::Result<u8>;

    #[zbus(property)]
    fn ssid(&self) -> zbus::Result<Vec<u8>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Offline,
    Wired,
    Wifi { name: String, strength: u8 },
    Other { name: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub link: Link,
    pub vpn: bool,
    /// The Wi-Fi radio is on.
    pub wireless: bool,
}

/// Classifies `NetworkManager`'s connection type.
fn link(kind: &str, name: String, strength: Option<u8>) -> Link {
    match kind {
        WIFI => Link::Wifi {
            name,
            strength: strength.unwrap_or(0),
        },
        ETHERNET => Link::Wired,
        _ => Link::Other { name },
    }
}

/// `NetworkManager`'s own VPNs and `WireGuard` connections; `tun` devices such as
/// Tailscale do not count.
fn is_vpn(kind: &str, vpn_flag: bool) -> bool {
    vpn_flag || kind == "wireguard"
}

async fn active(
    connection: &Connection,
    path: OwnedObjectPath,
) -> Result<ActiveConnectionProxy<'static>> {
    Ok(ActiveConnectionProxy::builder(connection)
        .path(path)
        .cache_properties(CacheProperties::No)
        .build()
        .await?)
}

/// Signal strength of the access point a wifi connection uses, if any.
async fn wifi_strength(connection: &Connection, active: &ActiveConnectionProxy<'_>) -> Option<u8> {
    let device = active.devices().await.ok()?.into_iter().next()?;
    let wireless = WirelessProxy::builder(connection)
        .path(device)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;

    let access_point = wireless.active_access_point().await.ok()?;
    if access_point.as_str() == "/" {
        return None;
    }

    AccessPointProxy::builder(connection)
        .path(access_point)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?
        .strength()
        .await
        .ok()
}

async fn read(connection: &Connection) -> Result<Network> {
    let manager = NetworkManagerProxy::builder(connection)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;

    let wireless = manager.wireless_enabled().await?;
    let mut vpn = false;
    for path in manager.active_connections().await? {
        let candidate = active(connection, path).await?;
        if is_vpn(&candidate.kind().await?, candidate.vpn().await?) {
            vpn = true;
        }
    }

    let primary = manager.primary_connection().await?;
    if primary.as_str() == "/" {
        return Ok(Network {
            link: Link::Offline,
            vpn,
            wireless,
        });
    }

    let primary = active(connection, primary).await?;
    let kind = primary.kind().await?;
    let strength = if kind == WIFI {
        wifi_strength(connection, &primary).await
    } else {
        None
    };

    Ok(Network {
        link: link(&kind, primary.id().await?, strength),
        vpn,
        wireless,
    })
}

const WATCHED_INTERFACES: &[&str] = &[
    "org.freedesktop.NetworkManager",
    "org.freedesktop.NetworkManager.Connection.Active",
    "org.freedesktop.NetworkManager.Device.Wireless",
    "org.freedesktop.NetworkManager.AccessPoint",
];

fn watch_rules() -> Result<Vec<MatchRule<'static>>> {
    WATCHED_INTERFACES
        .iter()
        .map(|interface| {
            Ok(MatchRule::builder()
                .msg_type(Type::Signal)
                .sender(SERVICE)
                .interface("org.freedesktop.DBus.Properties")
                .member("PropertiesChanged")
                .path_namespace("/org/freedesktop/NetworkManager")
                .arg(0, *interface)
                .build()?)
        })
        .collect()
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

/// Sends the network state now and after every change `NetworkManager`
/// announces. A failed re-read (e.g. a connection vanishing mid-read) keeps
/// the last state.
pub async fn watch_network(sender: &UnboundedSender<Option<Network>>) -> Result<()> {
    // Keep signal streams and method calls on separate connections so a burst
    // filling the stream queue cannot stall the socket reader and deadlock
    // replies to `read()`.
    let signals = Connection::system().await?;
    let queries = Connection::system().await?;

    let rules = watch_rules()?;
    let mut streams = Vec::with_capacity(rules.len());
    for rule in rules {
        streams.push(MessageStream::for_match_rule(rule, &signals, None).await?);
    }
    let mut changes = stream::select_all(streams);

    let mut last = read(&queries).await.ok();
    send(sender, last.clone())?;

    while let Some(closed) = next_batch(&mut changes).await {
        if let Ok(network) = read(&queries).await {
            let network = Some(network);
            if network != last {
                last = network;
                send(sender, last.clone())?;
            }
        }

        if closed {
            break;
        }
    }

    Err(eyre!("NetworkManager stopped sending changes"))
}

/// Turns the Wi-Fi radio on or off.
pub async fn set_wireless(enabled: bool) -> Result<()> {
    let connection = Connection::system().await?;
    NetworkManagerProxy::new(&connection)
        .await?
        .set_wireless_enabled(enabled)
        .await?;
    Ok(())
}

/// A saved Wi-Fi connection whose network is in range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedWifi {
    pub name: String,
    pub strength: u8,
    /// The Wi-Fi device is using it.
    pub active: bool,
    /// The saved connection's object path, for [`activate`].
    pub connection: String,
}

/// A saved Wi-Fi connection, in range or not.
#[derive(Debug)]
struct Saved {
    path: String,
    name: String,
    ssid: Vec<u8>,
}

/// The saved connections an access point is broadcasting, each with its
/// strongest signal: the active one first, then strongest.
fn in_range(saved: Vec<Saved>, visible: &[(Vec<u8>, u8)], active: Option<&str>) -> Vec<SavedWifi> {
    let mut networks: Vec<SavedWifi> = saved
        .into_iter()
        .filter_map(|saved| {
            let strength = visible
                .iter()
                .filter(|(ssid, _)| *ssid == saved.ssid)
                .map(|(_, strength)| *strength)
                .max()?;
            Some(SavedWifi {
                active: active == Some(saved.path.as_str()),
                name: saved.name,
                strength,
                connection: saved.path,
            })
        })
        .collect();

    networks.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then(b.strength.cmp(&a.strength))
            .then_with(|| a.name.cmp(&b.name))
    });
    networks
}

/// A Wi-Fi connection's name and SSID from its settings.
fn saved_wifi(
    path: String,
    settings: &HashMap<String, HashMap<String, OwnedVariant>>,
) -> Option<Saved> {
    let connection = settings.get("connection")?;
    let kind = String::try_from(connection.get("type")?.clone()).ok()?;
    if kind != WIFI {
        return None;
    }

    Some(Saved {
        path,
        name: String::try_from(connection.get("id")?.clone()).ok()?,
        ssid: Vec::<u8>::try_from(settings.get(WIFI)?.get("ssid")?.clone()).ok()?,
    })
}

/// The first Wi-Fi device's object path.
async fn wifi_device(connection: &Connection) -> Result<OwnedObjectPath> {
    let manager = NetworkManagerProxy::new(connection).await?;
    for path in manager.get_devices().await? {
        let device = DeviceProxy::builder(connection)
            .path(path.clone())
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        if device.device_type().await? == WIFI_DEVICE {
            return Ok(path);
        }
    }
    Err(eyre!("no wi-fi device"))
}

async fn wireless(
    connection: &Connection,
    device: OwnedObjectPath,
) -> Result<WirelessProxy<'static>> {
    Ok(WirelessProxy::builder(connection)
        .path(device)
        .cache_properties(CacheProperties::No)
        .build()
        .await?)
}

/// Saved Wi-Fi networks in range of the last scan.
pub async fn wifi_networks() -> Result<Vec<SavedWifi>> {
    let connection = Connection::system().await?;
    let device = wifi_device(&connection).await?;

    let mut visible = Vec::new();
    for path in wireless(&connection, device.clone())
        .await?
        .get_all_access_points()
        .await?
    {
        let Ok(point) = AccessPointProxy::builder(&connection)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await
        else {
            continue;
        };
        if let (Ok(ssid), Ok(strength)) = (point.ssid().await, point.strength().await) {
            visible.push((ssid, strength));
        }
    }

    let current = DeviceProxy::builder(&connection)
        .path(device)
        .cache_properties(CacheProperties::No)
        .build()
        .await?
        .active_connection()
        .await?;
    let current = if current.as_str() == "/" {
        None
    } else {
        active(&connection, current)
            .await?
            .connection()
            .await
            .ok()
            .map(|path| path.to_string())
    };

    let mut saved = Vec::new();
    for path in SettingsProxy::new(&connection)
        .await?
        .list_connections()
        .await?
    {
        let proxy = SavedConnectionProxy::builder(&connection)
            .path(path.clone())
            .build()
            .await?;
        if let Some(wifi) = proxy
            .get_settings()
            .await
            .ok()
            .and_then(|settings| saved_wifi(path.to_string(), &settings))
        {
            saved.push(wifi);
        }
    }

    Ok(in_range(saved, &visible, current.as_deref()))
}

/// Asks the Wi-Fi device to scan; `NetworkManager` refuses when it scanned
/// moments ago.
pub async fn scan() -> Result<()> {
    let connection = Connection::system().await?;
    let device = wifi_device(&connection).await?;
    wireless(&connection, device)
        .await?
        .request_scan(HashMap::new())
        .await?;
    Ok(())
}

/// Switches the Wi-Fi device to a saved connection.
pub async fn activate(saved: &str) -> Result<()> {
    let connection = Connection::system().await?;
    let device = wifi_device(&connection).await?;
    NetworkManagerProxy::new(&connection)
        .await?
        .activate_connection(
            &ObjectPath::try_from(saved)?,
            &device,
            &ObjectPath::try_from("/")?,
        )
        .await?;
    Ok(())
}

fn send(sender: &UnboundedSender<Option<Network>>, network: Option<Network>) -> Result<()> {
    sender
        .unbounded_send(network)
        .map_err(|_| eyre!("network receiver disconnected"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wifi_is_wifi() {
        assert_eq!(
            link(WIFI, "Hydrangea".to_owned(), Some(70)),
            Link::Wifi {
                name: "Hydrangea".to_owned(),
                strength: 70
            }
        );
    }

    #[test]
    fn wifi_without_access_point_is_zero() {
        assert_eq!(
            link(WIFI, "Hydrangea".to_owned(), None),
            Link::Wifi {
                name: "Hydrangea".to_owned(),
                strength: 0
            }
        );
    }

    #[test]
    fn ethernet_is_wired() {
        assert_eq!(link(ETHERNET, "Wired 1".to_owned(), None), Link::Wired);
    }

    #[test]
    fn other_kinds_keep_their_name() {
        assert_eq!(
            link("gsm", "Phone".to_owned(), None),
            Link::Other {
                name: "Phone".to_owned()
            }
        );
    }

    #[test]
    fn tun_is_not_a_vpn() {
        assert!(!is_vpn("tun", false));
    }

    #[test]
    fn wireguard_is_a_vpn() {
        assert!(is_vpn("wireguard", false));
    }

    #[test]
    fn nm_vpn_flag_is_a_vpn() {
        assert!(is_vpn("vpn", true));
    }

    fn saved(path: &str, ssid: &str) -> Saved {
        Saved {
            path: path.to_owned(),
            name: ssid.to_owned(),
            ssid: ssid.as_bytes().to_vec(),
        }
    }

    #[test]
    fn only_visible_networks_are_in_range() {
        let networks = in_range(
            vec![saved("/1", "Home"), saved("/2", "Cafe")],
            &[(b"Home".to_vec(), 40), (b"Neighbour".to_vec(), 90)],
            None,
        );
        assert_eq!(networks.len(), 1);
        assert_eq!(networks[0].name, "Home");
    }

    #[test]
    fn strongest_access_point_wins() {
        let networks = in_range(
            vec![saved("/1", "Home")],
            &[(b"Home".to_vec(), 40), (b"Home".to_vec(), 75)],
            None,
        );
        assert_eq!(networks[0].strength, 75);
    }

    #[test]
    fn active_first_then_strongest() {
        let networks = in_range(
            vec![
                saved("/1", "Weak"),
                saved("/2", "Strong"),
                saved("/3", "Current"),
            ],
            &[
                (b"Weak".to_vec(), 20),
                (b"Strong".to_vec(), 90),
                (b"Current".to_vec(), 50),
            ],
            Some("/3"),
        );
        let names: Vec<&str> = networks.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["Current", "Strong", "Weak"]);
        assert!(networks[0].active);
    }

    #[test]
    fn watch_rules_filter_to_watched_interfaces() {
        let rules: Vec<String> = watch_rules()
            .expect("valid rules")
            .into_iter()
            .map(|r| r.to_string())
            .collect();

        assert_eq!(rules.len(), WATCHED_INTERFACES.len());
        for (rule, interface) in rules.iter().zip(WATCHED_INTERFACES) {
            assert!(
                rule.contains(&format!("arg0='{interface}'")),
                "missing interface filter {interface} in rule: {rule}"
            );
            assert!(
                rule.contains("path_namespace='/org/freedesktop/NetworkManager'"),
                "missing path_namespace in rule: {rule}"
            );
        }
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

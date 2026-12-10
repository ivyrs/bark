//! The primary network connection and VPN state from `NetworkManager`.

use color_eyre::eyre::{Result, eyre};
use futures::StreamExt;
use futures::channel::mpsc::UnboundedSender;
use zbus::message::Type;
use zbus::proxy::CacheProperties;
use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath, proxy};

const SERVICE: &str = "org.freedesktop.NetworkManager";
const WIFI: &str = "802-11-wireless";
const ETHERNET: &str = "802-3-ethernet";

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
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.Device.Wireless",
    default_service = "org.freedesktop.NetworkManager"
)]
trait Wireless {
    #[zbus(property)]
    fn active_access_point(&self) -> zbus::Result<OwnedObjectPath>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.AccessPoint",
    default_service = "org.freedesktop.NetworkManager"
)]
trait AccessPoint {
    #[zbus(property)]
    fn strength(&self) -> zbus::Result<u8>;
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

/// Sends the network state now and after every change `NetworkManager`
/// announces. A failed re-read (e.g. a connection vanishing mid-read) keeps
/// the last state.
pub async fn watch_network(sender: &UnboundedSender<Option<Network>>) -> Result<()> {
    let connection = Connection::system().await?;

    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(SERVICE)
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .path_namespace("/org/freedesktop/NetworkManager")
        .build()?;
    let mut changes = MessageStream::for_match_rule(rule, &connection, None).await?;

    let mut last = read(&connection).await.ok();
    send(sender, last.clone())?;

    while changes.next().await.is_some() {
        if let Ok(network) = read(&connection).await {
            let network = Some(network);
            if network != last {
                last = network;
                send(sender, last.clone())?;
            }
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
}

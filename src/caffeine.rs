//! Caffeine: keeps the screen awake by stopping swayidle while it's on.
//!
//! GPUI can't hold a Wayland idle inhibitor and swayidle ignores logind's, so
//! the user unit is stopped and started instead. If Bark exits with caffeine
//! on, swayidle stays stopped until it is started again.

use color_eyre::eyre::Result;
use zbus::{Connection, OwnedObjectPath, proxy};

const UNIT: &str = "swayidle.service";

#[proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    fn load_unit(&self, name: &str) -> zbus::Result<OwnedObjectPath>;
    fn start_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
    fn stop_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
}

#[proxy(
    interface = "org.freedesktop.systemd1.Unit",
    default_service = "org.freedesktop.systemd1"
)]
trait Unit {
    #[zbus(property)]
    fn active_state(&self) -> zbus::Result<String>;
}

/// Caffeine is on when swayidle isn't running (or starting).
fn caffeinated(active_state: &str) -> bool {
    !matches!(active_state, "active" | "activating" | "reloading")
}

pub async fn active() -> Result<bool> {
    let connection = Connection::session().await?;
    let manager = ManagerProxy::new(&connection).await?;
    let path = manager.load_unit(UNIT).await?;
    let unit = UnitProxy::builder(&connection)
        .path(path)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;

    Ok(caffeinated(&unit.active_state().await?))
}

pub async fn set(on: bool) -> Result<()> {
    let connection = Connection::session().await?;
    let manager = ManagerProxy::new(&connection).await?;

    if on {
        manager.stop_unit(UNIT, "replace").await?;
    } else {
        manager.start_unit(UNIT, "replace").await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_swayidle_means_off() {
        assert!(!caffeinated("active"));
        assert!(!caffeinated("activating"));
    }

    #[test]
    fn stopped_swayidle_means_on() {
        assert!(caffeinated("inactive"));
        assert!(caffeinated("deactivating"));
        assert!(caffeinated("failed"));
    }
}

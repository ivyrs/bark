//! Session actions: logout, lock + suspend, reboot, shutdown.

use color_eyre::eyre::{Result, eyre};
use niri_ipc::{Action, Request, Response, socket::Socket};
use std::time::{Duration, Instant};
use zbus::Connection;

/// How long an armed button waits for its second press.
const ARM_WINDOW: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionAction {
    Logout,
    LockAndSuspend,
    Reboot,
    Shutdown,
}

/// A button that needs two presses within `ARM_WINDOW`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Arm {
    armed_at: Option<Instant>,
}

impl Arm {
    /// Returns `true` when this press should fire.
    pub fn press(&mut self, now: Instant) -> bool {
        if self.is_armed(now) {
            self.armed_at = None;
            true
        } else {
            self.armed_at = Some(now);
            false
        }
    }

    pub fn is_armed(&self, now: Instant) -> bool {
        self.armed_at
            .is_some_and(|armed| now.saturating_duration_since(armed) < ARM_WINDOW)
    }
}

async fn logind(method: &str) -> Result<()> {
    let connection = Connection::system().await?;
    connection
        .call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            method,
            &(false,),
        )
        .await?;
    Ok(())
}

fn niri_quit() -> Result<()> {
    let mut socket = Socket::connect()?;
    match socket.send(Request::Action(Action::Quit {
        skip_confirmation: true,
    }))? {
        Ok(Response::Handled) => Ok(()),
        Ok(other) => Err(eyre!("unexpected result: {other:?}")),
        Err(message) => Err(eyre!("niri rejected quit: {message}")),
    }
}

async fn start_user_unit(name: &str) -> Result<()> {
    let connection = Connection::session().await?;
    connection
        .call_method(
            Some("org.freedesktop.systemd1"),
            "/org/freedesktop/systemd1",
            Some("org.freedesktop.systemd1.Manager"),
            "StartUnit",
            &(name, "replace"),
        )
        .await?;
    Ok(())
}

pub async fn run(action: SessionAction) -> Result<()> {
    match action {
        SessionAction::Logout => niri_quit(),
        SessionAction::LockAndSuspend => {
            start_user_unit("desktop-lock.service").await?;
            logind("Suspend").await
        }
        SessionAction::Reboot => logind("Reboot").await,
        SessionAction::Shutdown => logind("PowerOff").await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_press_only_arms() {
        let t0 = Instant::now();
        let mut arm = Arm::default();
        assert!(!arm.press(t0));
        assert!(arm.is_armed(t0));
    }

    #[test]
    fn second_press_in_time_fires() {
        let t0 = Instant::now();
        let mut arm = Arm::default();
        arm.press(t0);
        assert!(arm.press(t0 + Duration::from_secs(2)));
        assert!(!arm.is_armed(t0 + Duration::from_secs(2)));
    }

    #[test]
    fn late_second_press_arms_again() {
        let t0 = Instant::now();
        let mut arm = Arm::default();
        arm.press(t0);
        assert!(!arm.press(t0 + Duration::from_secs(4)));
        assert!(arm.is_armed(t0 + Duration::from_secs(4)));
    }
}

//! `bark msg <command>`: keybinds reach the running Bark over D-Bus.

use color_eyre::eyre::{Result, eyre};
use futures::channel::{mpsc::UnboundedSender, oneshot};
use zbus::{Connection, connection, fdo, interface};

const NAME: &str = "rs.ivy.Bark";
const PATH: &str = "/rs/ivy/Bark";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Dismiss,
    DismissAll,
    Dnd,
    Reload,
    ControlCentre,
    WallpaperNext,
}

impl Command {
    pub const USAGE: &str =
        "usage: bark msg <dismiss|dismiss-all|dnd|reload|control-centre|wallpaper-next>";

    pub fn parse(arg: &str) -> Option<Self> {
        match arg {
            "dismiss" => Some(Self::Dismiss),
            "dismiss-all" => Some(Self::DismissAll),
            "dnd" => Some(Self::Dnd),
            "reload" => Some(Self::Reload),
            "control-centre" => Some(Self::ControlCentre),
            "wallpaper-next" => Some(Self::WallpaperNext),
            _ => None,
        }
    }

    fn method(self) -> &'static str {
        match self {
            Self::Dismiss => "Dismiss",
            Self::DismissAll => "DismissAll",
            Self::Dnd => "ToggleDnd",
            Self::Reload => "Reload",
            Self::ControlCentre => "ToggleControlCentre",
            Self::WallpaperNext => "NextWallpaper",
        }
    }
}

/// A command for the UI; `Reload` carries where to report the outcome.
pub enum Request {
    Run(Command),
    Reload(oneshot::Sender<Result<(), String>>),
}

struct Server {
    sender: UnboundedSender<Request>,
}

impl Server {
    fn run(&self, command: Command) -> fdo::Result<()> {
        self.sender
            .unbounded_send(Request::Run(command))
            .map_err(|_| fdo::Error::Failed("bark is shutting down".to_owned()))
    }
}

#[interface(name = "rs.ivy.Bark")]
impl Server {
    fn dismiss(&self) -> fdo::Result<()> {
        self.run(Command::Dismiss)
    }

    fn dismiss_all(&self) -> fdo::Result<()> {
        self.run(Command::DismissAll)
    }

    fn toggle_dnd(&self) -> fdo::Result<()> {
        self.run(Command::Dnd)
    }

    fn toggle_control_centre(&self) -> fdo::Result<()> {
        self.run(Command::ControlCentre)
    }

    fn next_wallpaper(&self) -> fdo::Result<()> {
        self.run(Command::WallpaperNext)
    }

    async fn reload(&self) -> fdo::Result<()> {
        let (reply, outcome) = oneshot::channel();
        self.sender
            .unbounded_send(Request::Reload(reply))
            .map_err(|_| fdo::Error::Failed("bark is shutting down".to_owned()))?;

        match outcome.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(message)) => Err(fdo::Error::Failed(message)),
            Err(_) => Err(fdo::Error::Failed("bark dropped the reload".to_owned())),
        }
    }
}

/// Serves `rs.ivy.Bark`; keep the connection alive to keep serving.
pub async fn serve(sender: UnboundedSender<Request>) -> Result<Connection> {
    Ok(connection::Builder::session()
        .name(NAME)
        .replace_existing_names(false)
        .serve_at(PATH, Server { sender })
        .build()
        .await?)
}

/// Sends `command` to the running Bark.
pub fn send(command: Command) -> Result<()> {
    zbus::block_on(async {
        let connection = Connection::session().await?;
        connection
            .call_method(Some(NAME), PATH, Some(NAME), command.method(), &())
            .await
            .map_err(|error| match error {
                // Standard error names arrive as `fdo::Error`.
                zbus::Error::FDO(error) => match *error {
                    fdo::Error::Failed(message) => eyre!(message),
                    fdo::Error::ServiceUnknown(_) => eyre!("bark isn't running"),
                    other => eyre!(other),
                },
                other => eyre!(other),
            })?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        assert_eq!(Command::parse("dismiss"), Some(Command::Dismiss));
        assert_eq!(Command::parse("dismiss-all"), Some(Command::DismissAll));
        assert_eq!(Command::parse("dnd"), Some(Command::Dnd));
        assert_eq!(Command::parse("reload"), Some(Command::Reload));
        assert_eq!(
            Command::parse("control-centre"),
            Some(Command::ControlCentre)
        );
        assert_eq!(Command::parse("launch"), None);
    }

    #[test]
    fn wallpaper_next_parses() {
        assert_eq!(
            Command::parse("wallpaper-next"),
            Some(Command::WallpaperNext)
        );
    }
}

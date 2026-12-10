use color_eyre::eyre::{Result, eyre};
use futures::channel::mpsc::UnboundedSender;
use niri_ipc::{
    KeyboardLayouts, Request, Response, Window, Workspace,
    socket::Socket,
    state::{EventStreamState, EventStreamStatePart},
};
use std::collections::HashMap;

/// Names of the outputs niri currently has, such as `eDP-1`, sorted.
pub fn output_names() -> Result<Vec<String>> {
    let mut socket = Socket::connect()?;

    match socket.send(Request::Outputs)? {
        Ok(Response::Outputs(outputs)) => {
            let mut names: Vec<_> = outputs.into_keys().collect();
            names.sort();
            Ok(names)
        }
        Ok(other) => Err(eyre!("unexpected result: {other:?}")),
        Err(message) => Err(eyre!("niri rejected request: {message}")),
    }
}

/// What the bar needs from niri, sent whole after every change.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// Sorted by index on their output.
    pub workspaces: Vec<Workspace>,
    pub windows: HashMap<u64, Window>,
    pub keyboard: Option<KeyboardLayouts>,
}

impl Snapshot {
    fn from_state(state: &EventStreamState) -> Self {
        let mut workspaces: Vec<_> = state.workspaces.workspaces.values().cloned().collect();
        workspaces.sort_by_key(|ws| ws.idx);

        Self {
            workspaces,
            windows: state.windows.windows.clone(),
            keyboard: state.keyboard_layouts.keyboard_layouts.clone(),
        }
    }
}

/// Follows niri's event stream, sending a snapshot after every change.
pub fn watch(sender: &UnboundedSender<Snapshot>) -> Result<()> {
    let mut socket = Socket::connect()?;

    let reply = socket.send(Request::EventStream)?;

    match reply {
        Ok(Response::Handled) => {}
        Ok(other) => return Err(eyre!("unexpected result: {other:?}")),
        Err(message) => return Err(eyre!("niri rejected request: {message}")),
    }

    let mut state = EventStreamState::default();
    let mut read_event = socket.read_events();

    loop {
        let event = read_event()?;

        if state.apply(event).is_none() {
            sender
                .unbounded_send(Snapshot::from_state(&state))
                .map_err(|_| eyre!("niri snapshot receiver disconnected"))?;
        }
    }
}

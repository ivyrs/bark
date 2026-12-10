use color_eyre::eyre::{Result, eyre};
use futures::channel::mpsc::UnboundedSender;
use niri_ipc::{
    Request, Response, Workspace,
    socket::Socket,
    state::{EventStreamStatePart, WorkspacesState},
};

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

pub fn watch_workspaces(sender: &UnboundedSender<Vec<Workspace>>) -> Result<()> {
    let mut socket = Socket::connect()?;

    let reply = socket.send(Request::EventStream)?;

    match reply {
        Ok(Response::Handled) => {}
        Ok(other) => return Err(eyre!("unexpected result: {other:?}")),
        Err(message) => return Err(eyre!("niri rejected request: {message}")),
    }

    let mut state = WorkspacesState::default();
    let mut read_event = socket.read_events();

    loop {
        let event = read_event()?;

        if state.apply(event).is_none() {
            let mut workspaces: Vec<_> = state.workspaces.values().cloned().collect();

            workspaces.sort_by_key(|ws| ws.idx);

            sender
                .unbounded_send(workspaces)
                .map_err(|_| eyre!("workspace receiver disconnected"))?;
        }
    }
}

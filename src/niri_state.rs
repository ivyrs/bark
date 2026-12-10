use crate::compositors::niri::{self, Snapshot};
use crate::outputs;
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{App, Context, DisplayId, Entity};
use std::thread;

/// niri's state, shared by every bar. Owns the single event stream.
pub struct NiriState {
    /// `None` until niri sends its first update, or after the stream ends.
    snapshot: Option<Snapshot>,
}

impl NiriState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded();

        // niri's event stream blocks, so it gets its own OS thread rather than
        // a slot on GPUI's executors.
        thread::spawn(move || {
            if let Err(error) = niri::watch(&sender) {
                eprintln!("niri event stream stopped: {error}");
            }
        });

        // Awaiting the receiver on the foreground executor wakes the UI only
        // when niri actually sends something; no polling timer needed.
        cx.spawn(async move |this, cx| {
            while let Some(snapshot) = receiver.next().await {
                let updated = this.update(cx, |this, cx| {
                    this.snapshot = Some(snapshot);
                    cx.notify();
                });

                if updated.is_err() {
                    return;
                }
            }

            // The sender was dropped: the niri thread has stopped.
            let _ = this.update(cx, |this, cx| {
                this.snapshot = None;
                cx.notify();
            });
        })
        .detach();

        Self { snapshot: None }
    }

    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }
}

/// The display niri's focused workspace is on, if it can be matched.
pub fn focused_display(state: &Entity<NiriState>, cx: &App) -> Option<DisplayId> {
    let snapshot = state.read(cx).snapshot()?;
    let output = snapshot
        .workspaces
        .iter()
        .find(|ws| ws.is_focused)?
        .output
        .as_deref()?;
    let wanted = outputs::output_uuid(output);

    cx.displays()
        .into_iter()
        .find(|display| display.uuid().ok() == Some(wanted))
        .map(|display| display.id())
}

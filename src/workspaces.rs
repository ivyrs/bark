use crate::compositors::niri;
use crate::theme::{ACCENT, MUTED, TEXT};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AnyElement, Context, Hsla, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb,
    transparent_black,
};
use niri_ipc::Workspace;
use std::thread;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Focused,
    Occupied,
    Empty,
}

fn look(workspace: &Workspace) -> Look {
    if workspace.is_focused {
        Look::Focused
    } else if workspace.active_window_id.is_some() {
        Look::Occupied
    } else {
        Look::Empty
    }
}

fn label(workspace: &Workspace) -> String {
    format!("{:02}", workspace.idx)
}

fn item(workspace: &Workspace) -> impl IntoElement {
    let (text, underline): (u32, Hsla) = match look(workspace) {
        Look::Focused => (ACCENT, rgb(ACCENT).into()),
        Look::Occupied => (TEXT, transparent_black()),
        Look::Empty => (MUTED, transparent_black()),
    };

    // Every item carries the 2px underline so they all keep the same height;
    // only the focused one paints it.
    div()
        .pt(px(5.))
        .pb(px(3.))
        .line_height(px(16.))
        .border_b_2()
        .border_color(underline)
        .text_color(rgb(text))
        .child(label(workspace))
}

pub struct Workspaces {
    /// `None` until niri sends its first update, or after the stream ends.
    workspaces: Option<Vec<Workspace>>,
}

impl Workspaces {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded();

        // niri's event stream blocks, so it gets its own OS thread rather than
        // a slot on GPUI's executors.
        thread::spawn(move || {
            if let Err(error) = niri::watch_workspaces(&sender) {
                eprintln!("workspace event stream stopped: {error}");
            }
        });

        // Awaiting the receiver on the foreground executor wakes the UI only
        // when niri actually sends something; no polling timer needed.
        cx.spawn(async move |this, cx| {
            while let Some(workspaces) = receiver.next().await {
                let updated = this.update(cx, |this, cx| {
                    this.workspaces = Some(workspaces);
                    cx.notify();
                });

                if updated.is_err() {
                    return;
                }
            }

            // The sender was dropped: the niri thread has stopped.
            let _ = this.update(cx, |this, cx| {
                this.workspaces = None;
                cx.notify();
            });
        })
        .detach();

        Self { workspaces: None }
    }
}

impl Render for Workspaces {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let element: AnyElement = match &self.workspaces {
            Some(workspaces) => div()
                .flex()
                .items_center()
                .gap(px(12.))
                .children(workspaces.iter().map(item))
                .into_any_element(),
            None => div()
                .text_color(rgb(MUTED))
                .child("niri unavailable")
                .into_any_element(),
        };

        element
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(idx: u8, is_focused: bool, active_window_id: Option<u64>) -> Workspace {
        Workspace {
            id: u64::from(idx),
            idx,
            name: None,
            output: Some("eDP-1".to_owned()),
            is_urgent: false,
            is_active: is_focused,
            is_focused,
            active_window_id,
        }
    }

    #[test]
    fn focused_wins_over_occupied() {
        assert_eq!(look(&workspace(2, true, Some(7))), Look::Focused);
    }

    #[test]
    fn windows_mean_occupied() {
        assert_eq!(look(&workspace(2, false, Some(7))), Look::Occupied);
    }

    #[test]
    fn no_windows_means_empty() {
        assert_eq!(look(&workspace(2, false, None)), Look::Empty);
    }

    #[test]
    fn labels_are_two_digits() {
        assert_eq!(label(&workspace(3, false, None)), "03");
        assert_eq!(label(&workspace(12, false, None)), "12");
    }
}

use crate::compositors::niri;
use crate::theme::{ACCENT, MUTED, STRONG, TEXT};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    AnyElement, Context, Entity, Hsla, IntoElement, ParentElement, Render, Styled, Window, div, px,
    rgb, transparent_black,
};
use niri_ipc::Workspace;
use std::thread;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Focused,
    Active,
    Occupied,
    Empty,
}

fn look(workspace: &Workspace) -> Look {
    if workspace.is_focused {
        Look::Focused
    } else if workspace.is_active {
        Look::Active
    } else if workspace.active_window_id.is_some() {
        Look::Occupied
    } else {
        Look::Empty
    }
}

fn label(workspace: &Workspace) -> String {
    format!("{:02}", workspace.idx)
}

/// The workspaces on `output`, or every workspace when it is unknown.
fn on_output<'a>(workspaces: &'a [Workspace], output: Option<&str>) -> Vec<&'a Workspace> {
    workspaces
        .iter()
        .filter(|workspace| output.is_none_or(|output| workspace.output.as_deref() == Some(output)))
        .collect()
}

fn item(workspace: &Workspace) -> impl IntoElement {
    let (text, underline): (u32, Hsla) = match look(workspace) {
        Look::Focused => (ACCENT, rgb(ACCENT).into()),
        Look::Active => (TEXT, rgb(STRONG).into()),
        Look::Occupied => (TEXT, transparent_black()),
        Look::Empty => (MUTED, transparent_black()),
    };

    // Every item carries the 2px underline so they all keep the same height;
    // only focused and active ones paint it.
    div()
        .pt(px(5.))
        .pb(px(3.))
        .line_height(px(16.))
        .border_b_2()
        .border_color(underline)
        .text_color(rgb(text))
        .child(label(workspace))
}

/// niri's workspaces, shared by every bar. Owns the single event stream.
pub struct WorkspaceList {
    /// `None` until niri sends its first update, or after the stream ends.
    workspaces: Option<Vec<Workspace>>,
}

impl WorkspaceList {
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

/// One bar's view of the workspace list, limited to its output.
pub struct Workspaces {
    list: Entity<WorkspaceList>,
    output: Option<String>,
}

impl Workspaces {
    pub fn new(
        list: Entity<WorkspaceList>,
        output: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        // Re-render whenever the shared list changes.
        cx.observe(&list, |_, _, cx| cx.notify()).detach();
        Self { list, output }
    }
}

impl Render for Workspaces {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let element: AnyElement = match &self.list.read(cx).workspaces {
            Some(workspaces) => div()
                .flex()
                .items_center()
                .gap(px(12.))
                .children(
                    on_output(workspaces, self.output.as_deref())
                        .into_iter()
                        .map(item),
                )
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

    fn workspace(
        idx: u8,
        output: &str,
        is_active: bool,
        is_focused: bool,
        active_window_id: Option<u64>,
    ) -> Workspace {
        Workspace {
            id: u64::from(idx),
            idx,
            name: None,
            output: Some(output.to_owned()),
            is_urgent: false,
            is_active,
            is_focused,
            active_window_id,
        }
    }

    fn plain(idx: u8, is_focused: bool, active_window_id: Option<u64>) -> Workspace {
        workspace(idx, "eDP-1", is_focused, is_focused, active_window_id)
    }

    #[test]
    fn focused_wins_over_occupied() {
        assert_eq!(look(&plain(2, true, Some(7))), Look::Focused);
    }

    #[test]
    fn windows_mean_occupied() {
        assert_eq!(look(&plain(2, false, Some(7))), Look::Occupied);
    }

    #[test]
    fn no_windows_means_empty() {
        assert_eq!(look(&plain(2, false, None)), Look::Empty);
    }

    #[test]
    fn active_on_unfocused_output_is_active() {
        assert_eq!(
            look(&workspace(1, "DP-1", true, false, Some(4))),
            Look::Active
        );
    }

    #[test]
    fn focused_wins_over_active() {
        assert_eq!(
            look(&workspace(1, "DP-1", true, true, Some(4))),
            Look::Focused
        );
    }

    #[test]
    fn labels_are_two_digits() {
        assert_eq!(label(&plain(3, false, None)), "03");
        assert_eq!(label(&plain(12, false, None)), "12");
    }

    fn mixed() -> Vec<Workspace> {
        vec![
            workspace(1, "eDP-1", false, false, Some(13)),
            workspace(1, "DP-1", true, false, None),
            workspace(2, "eDP-1", true, true, Some(3)),
        ]
    }

    #[test]
    fn keeps_only_this_outputs_workspaces() {
        let workspaces = mixed();
        let kept: Vec<_> = on_output(&workspaces, Some("eDP-1"))
            .iter()
            .map(|ws| ws.idx)
            .collect();
        assert_eq!(kept, vec![1, 2]);
    }

    #[test]
    fn no_output_keeps_everything() {
        assert_eq!(on_output(&mixed(), None).len(), 3);
    }
}

use crate::compositors::niri::Snapshot;
use crate::niri_state::NiriState;
use crate::theme::TEXT;
use gpui::{Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb};

/// Title of the active window on the workspace showing on `output`, or on the
/// focused workspace when the output is unknown.
fn active_title<'a>(snapshot: &'a Snapshot, output: Option<&str>) -> Option<&'a str> {
    let workspace = snapshot.workspaces.iter().find(|ws| match output {
        Some(output) => ws.is_active && ws.output.as_deref() == Some(output),
        None => ws.is_focused,
    })?;

    let window = snapshot.windows.get(&workspace.active_window_id?)?;
    window.title.as_deref()
}

/// The active window's title on one bar's output.
pub struct WindowTitle {
    state: Entity<NiriState>,
    output: Option<String>,
}

impl WindowTitle {
    pub fn new(state: Entity<NiriState>, output: Option<String>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { state, output }
    }
}

impl Render for WindowTitle {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self
            .state
            .read(cx)
            .snapshot()
            .and_then(|snapshot| active_title(snapshot, self.output.as_deref()))
            .map(str::to_owned);

        div()
            .max_w(px(480.))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_color(rgb(TEXT))
            .children(title)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niri_ipc::{Window as NiriWindow, WindowLayout, Workspace};

    fn workspace(
        id: u64,
        output: &str,
        is_active: bool,
        is_focused: bool,
        window: Option<u64>,
    ) -> Workspace {
        Workspace {
            id,
            idx: 1,
            name: None,
            output: Some(output.to_owned()),
            is_urgent: false,
            is_active,
            is_focused,
            active_window_id: window,
        }
    }

    fn window(id: u64, title: Option<&str>) -> NiriWindow {
        NiriWindow {
            id,
            title: title.map(str::to_owned),
            app_id: None,
            pid: None,
            workspace_id: None,
            is_focused: false,
            is_floating: false,
            is_urgent: false,
            layout: WindowLayout {
                pos_in_scrolling_layout: None,
                tile_size: (0.0, 0.0),
                window_size: (0, 0),
                tile_pos_in_workspace_view: None,
                window_offset_in_tile: (0.0, 0.0),
            },
            focus_timestamp: None,
        }
    }

    fn snapshot(workspaces: Vec<Workspace>, windows: Vec<NiriWindow>) -> Snapshot {
        Snapshot {
            workspaces,
            windows: windows.into_iter().map(|w| (w.id, w)).collect(),
            keyboard: None,
        }
    }

    fn two_outputs() -> Snapshot {
        snapshot(
            vec![
                workspace(1, "eDP-1", false, false, Some(13)),
                workspace(2, "eDP-1", true, false, Some(36)),
                workspace(9, "DP-1", true, true, Some(3)),
            ],
            vec![
                window(13, Some("vesktop")),
                window(36, Some("emacs")),
                window(3, Some("discord")),
            ],
        )
    }

    #[test]
    fn uses_the_active_workspace_on_this_output() {
        assert_eq!(active_title(&two_outputs(), Some("eDP-1")), Some("emacs"));
        assert_eq!(active_title(&two_outputs(), Some("DP-1")), Some("discord"));
    }

    #[test]
    fn unknown_output_uses_the_focused_workspace() {
        assert_eq!(active_title(&two_outputs(), None), Some("discord"));
    }

    #[test]
    fn empty_workspace_has_no_title() {
        let snapshot = snapshot(vec![workspace(1, "eDP-1", true, true, None)], vec![]);
        assert_eq!(active_title(&snapshot, Some("eDP-1")), None);
    }

    #[test]
    fn missing_window_has_no_title() {
        let snapshot = snapshot(vec![workspace(1, "eDP-1", true, true, Some(99))], vec![]);
        assert_eq!(active_title(&snapshot, Some("eDP-1")), None);
    }

    #[test]
    fn untitled_window_has_no_title() {
        let snapshot = snapshot(
            vec![workspace(1, "eDP-1", true, true, Some(4))],
            vec![window(4, None)],
        );
        assert_eq!(active_title(&snapshot, Some("eDP-1")), None);
    }
}

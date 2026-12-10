use crate::niri_state::NiriState;
use crate::theme::ACCENT;
use gpui::{Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, rgb};
use niri_ipc::KeyboardLayouts;

/// Short label for an xkb layout name: the first word in its parentheses
/// (`English (UK, Macintosh)` -> `UK`), else its first three letters.
fn short_label(name: &str) -> String {
    let bracketed = name.split_once('(').and_then(|(_, rest)| {
        rest.trim_start()
            .split(|c: char| c == ',' || c == ')' || c.is_whitespace())
            .next()
            .filter(|word| !word.is_empty())
    });

    match bracketed {
        Some(word) => word.to_uppercase(),
        None => name
            .trim()
            .chars()
            .take(3)
            .collect::<String>()
            .to_uppercase(),
    }
}

/// The current layout's label, or `None` when there is nothing to switch
/// between (fewer than two layouts) or niri's index is out of range.
fn current_label(layouts: &KeyboardLayouts) -> Option<String> {
    if layouts.names.len() < 2 {
        return None;
    }

    layouts
        .names
        .get(usize::from(layouts.current_idx))
        .map(|name| short_label(name))
}

/// The current keyboard layout, shown only when there are several.
pub struct KeyboardLayout {
    state: Entity<NiriState>,
}

impl KeyboardLayout {
    pub fn new(state: Entity<NiriState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { state }
    }
}

impl Render for KeyboardLayout {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = self
            .state
            .read(cx)
            .snapshot()
            .and_then(|snapshot| snapshot.keyboard.as_ref())
            .and_then(current_label);

        div().text_color(rgb(ACCENT)).children(label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layouts(names: &[&str], current_idx: u8) -> KeyboardLayouts {
        KeyboardLayouts {
            names: names.iter().map(|&name| name.to_owned()).collect(),
            current_idx,
        }
    }

    const MINE: [&str; 2] = ["English (UK, Macintosh)", "English (US)"];

    #[test]
    fn uses_first_word_in_parentheses() {
        assert_eq!(short_label("English (UK, Macintosh)"), "UK");
        assert_eq!(short_label("English (US)"), "US");
    }

    #[test]
    fn falls_back_to_three_letters() {
        assert_eq!(short_label("German"), "GER");
    }

    #[test]
    fn counts_characters_not_bytes() {
        assert_eq!(short_label("Ελληνικά"), "ΕΛΛ");
    }

    #[test]
    fn single_layout_is_hidden() {
        assert_eq!(current_label(&layouts(&["English (US)"], 0)), None);
    }

    #[test]
    fn current_layout_is_labelled() {
        assert_eq!(current_label(&layouts(&MINE, 1)).as_deref(), Some("US"));
    }

    #[test]
    fn out_of_range_index_is_hidden() {
        assert_eq!(current_label(&layouts(&MINE, 5)), None);
    }
}

use crate::Settings;
use crate::niri_state::NiriState;
use crate::theme::ACCENT;
use gpui::{Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, rgb};
use niri_ipc::KeyboardLayouts;
use std::collections::HashMap;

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

/// The current layout's label (a configured one wins), or `None` when there
/// is nothing to switch between (fewer than two layouts) or niri's index is
/// out of range.
fn current_label(layouts: &KeyboardLayouts, labels: &HashMap<String, String>) -> Option<String> {
    if layouts.names.len() < 2 {
        return None;
    }

    let name = layouts.names.get(usize::from(layouts.current_idx))?;
    Some(
        labels
            .get(name)
            .cloned()
            .unwrap_or_else(|| short_label(name)),
    )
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

    pub fn is_visible(&self, cx: &gpui::App) -> bool {
        self.state
            .read(cx)
            .snapshot()
            .and_then(|snapshot| snapshot.keyboard.as_ref())
            .and_then(|layouts| current_label(layouts, &cx.global::<Settings>().0.keyboard.labels))
            .is_some()
    }
}

impl Render for KeyboardLayout {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = self
            .state
            .read(cx)
            .snapshot()
            .and_then(|snapshot| snapshot.keyboard.as_ref())
            .and_then(|layouts| current_label(layouts, &cx.global::<Settings>().0.keyboard.labels));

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
        assert_eq!(
            current_label(&layouts(&["English (US)"], 0), &HashMap::new()),
            None
        );
    }

    #[test]
    fn current_layout_is_labelled() {
        assert_eq!(
            current_label(&layouts(&MINE, 1), &HashMap::new()).as_deref(),
            Some("US")
        );
    }

    #[test]
    fn configured_label_wins() {
        let labels = HashMap::from([("English (US)".to_owned(), "us".to_owned())]);
        assert_eq!(
            current_label(&layouts(&MINE, 1), &labels).as_deref(),
            Some("us")
        );
        assert_eq!(
            current_label(&layouts(&MINE, 0), &labels).as_deref(),
            Some("UK")
        );
    }

    #[test]
    fn out_of_range_index_is_hidden() {
        assert_eq!(current_label(&layouts(&MINE, 5), &HashMap::new()), None);
    }
}

use crate::theme::{EMPHASIS, MUTED};
use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb};
use jiff::Zoned;
use std::time::Duration;

/// Splits a time into the bar's two parts: `18:22` and `THU 10 DEC`.
pub fn format_clock(time: &Zoned) -> (String, String) {
    let clock = time.strftime("%H:%M").to_string();
    let date = time.strftime("%a %-d %b").to_string().to_uppercase();
    (clock, date)
}

pub struct Clock;

impl Clock {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;

                // `update` fails once the clock entity has been dropped.
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();

        Self
    }
}

impl Render for Clock {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (time, date) = format_clock(&Zoned::now());

        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().text_color(rgb(EMPHASIS)).child(time))
            .child(div().text_color(rgb(MUTED)).text_size(px(11.)).child(date))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_time_and_uppercase_date() -> Result<(), jiff::Error> {
        let time: Zoned = "2026-12-10T18:22:05[UTC]".parse()?;
        assert_eq!(
            format_clock(&time),
            ("18:22".to_owned(), "THU 10 DEC".to_owned())
        );
        Ok(())
    }

    #[test]
    fn single_digit_day_has_no_padding() -> Result<(), jiff::Error> {
        let time: Zoned = "2026-12-03T09:05:00[UTC]".parse()?;
        assert_eq!(
            format_clock(&time),
            ("09:05".to_owned(), "THU 3 DEC".to_owned())
        );
        Ok(())
    }
}

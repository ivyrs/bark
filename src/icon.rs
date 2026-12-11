//! Small pixel-art icons drawn on the same 2px cell grid as `dither`.

use gpui::{Bounds, IntoElement, ParentElement, Styled, canvas, div, fill, point, px, rgb, size};

/// Logical pixel size of one sprite cell, matching `dither::METER_CELL`.
const CELL: f32 = 2.0;

/// Fixed logical box so icons align cleanly in columns and bar rows.
const BOX_WIDTH: f32 = 16.0;
const BOX_HEIGHT: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Wifi,
    Wired,
    Offline,
    Bluetooth,
    Dnd,
    Caffeine,
    VolumeHigh,
    VolumeLow,
    VolumeMute,
    Battery,
    Charging,
    Brightness,
    Prev,
    Play,
    Pause,
    Next,
}

impl Icon {
    const fn rows(self) -> &'static [&'static str] {
        match self {
            Self::Wifi => &[
                "XXXX........",
                "XXXXXX......",
                "....XXXX....",
                ".....XXXX...",
                "XXX....XX...",
                "XXXXX..XXX..",
                "...XXX..XX..",
                "....XX...XX.",
                "XX...XX..XX.",
                "XXX..XX..XX.",
                "XXX..XX..XX.",
            ],
            Self::Wired => &[
                "..XXX..", "..X.X..", "...X...", "XXXXXXX", "X..X..X", "X.....X",
            ],
            Self::Offline => &[
                ".......X...X",
                "........X.X.",
                ".........X..",
                "........X.X.",
                ".......X...X",
                "XXX.........",
                "XXXXX.......",
                "...XXX......",
                "....XX......",
                "XX...XX.....",
                "XXX..XX.....",
                "XXX..XX.....",
            ],
            Self::Bluetooth => &[
                "....XX....",
                "....XXX...",
                "....XXXX..",
                "XX..XX.XX.",
                ".XX.XX..XX",
                "..XXXX.XX.",
                "...XXXX...",
                "...XXXX...",
                "..XXXX.XX.",
                ".XX.XX..XX",
                "XX..XX.XX.",
                "....XXXX..",
                "....XXX...",
                "....XX....",
            ],
            Self::Dnd => &[
                "....XXX.....",
                "..XXXX......",
                ".XXXX.......",
                ".XXX........",
                "XXXX........",
                "XXXX........",
                "XXXX........",
                "XXXXX.....X.",
                ".XXXXX...XX.",
                ".XXXXXXXXX..",
                "..XXXXXXX...",
                "....XXXX....",
            ],
            Self::Caffeine => &[
                ".X.X...", ".......", "XXXXXX.", "X...X.X", "X...XX.", "XXXXX..",
            ],
            Self::VolumeHigh => &[
                "...X...", "..XX.X.", "XXXX..X", "XXXX..X", "XXXX..X", "..XX.X.", "...X...",
            ],
            Self::VolumeLow => &[
                "...X...", "..XX...", "XXXX.X.", "XXXX.X.", "XXXX.X.", "..XX...", "...X...",
            ],
            Self::VolumeMute => &[
                "...X....", "..XX....", "XXXX.X.X", "XXXX..X.", "XXXX.X.X", "..XX....", "...X....",
            ],
            Self::Battery => &["XXXXXXX.", "X.....X.", "X.....XX", "X.....X.", "XXXXXXX."],
            Self::Charging => &[
                "...XX.", "..XX..", ".XX...", "XXXXXX", "...XX.", "..XX..", ".XX...",
            ],
            Self::Brightness => &[
                "...X...", ".X...X.", "..XXX..", "X.XXX.X", "..XXX..", ".X...X.", "...X...",
            ],
            Self::Prev => &["X...X", "X..XX", "X.XXX", "X..XX", "X...X"],
            Self::Play => &["X...", "XX..", "XXX.", "XX..", "X..."],
            Self::Pause => &["XX.XX", "XX.XX", "XX.XX", "XX.XX", "XX.XX"],
            Self::Next => &["X...X", "XX..X", "XXX.X", "XX..X", "X...X"],
        }
    }

    const fn cell(self) -> f32 {
        match self {
            // Finer 1px step keeps diagonals and curves crisp while matching the 2px stroke weight.
            Self::Wifi | Self::Offline | Self::Bluetooth | Self::Dnd => 1.0,
            _ => CELL,
        }
    }
}

#[allow(clippy::cast_precision_loss)] // sprite dimensions are tiny
fn sprite(icon: Icon, colour: u32) -> impl IntoElement {
    let rows = icon.rows();
    let cell = icon.cell();
    let cols = rows.first().map_or(0, |row| row.len());
    let width = cols as f32 * cell;
    let height = rows.len() as f32 * cell;

    canvas(
        |_, _, _| (),
        move |bounds: Bounds<_>, (), window, _| {
            for (r, row) in rows.iter().enumerate() {
                for (c, byte) in row.bytes().enumerate() {
                    if byte == b'X' {
                        let origin = point(
                            bounds.origin.x + px(c as f32 * cell),
                            bounds.origin.y + px(r as f32 * cell),
                        );
                        let quad = Bounds::new(origin, size(px(cell), px(cell)));
                        window.paint_quad(fill(quad, rgb(colour)));
                    }
                }
            }
        },
    )
    .w(px(width))
    .h(px(height))
}

/// Paints `icon` in `colour`, centred inside a fixed 16x16 logical-pixel box.
pub fn paint(icon: Icon, colour: u32) -> impl IntoElement {
    div()
        .w(px(BOX_WIDTH))
        .h(px(BOX_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .child(sprite(icon, colour))
}

/// Paints `icon` in `colour` flush left inside the same 16x16 box (for stacked layouts).
pub fn paint_left(icon: Icon, colour: u32) -> impl IntoElement {
    div()
        .w(px(BOX_WIDTH))
        .h(px(BOX_HEIGHT))
        .flex()
        .items_center()
        .child(sprite(icon, colour))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Icon; 16] = [
        Icon::Wifi,
        Icon::Wired,
        Icon::Offline,
        Icon::Bluetooth,
        Icon::Dnd,
        Icon::Caffeine,
        Icon::VolumeHigh,
        Icon::VolumeLow,
        Icon::VolumeMute,
        Icon::Battery,
        Icon::Charging,
        Icon::Brightness,
        Icon::Prev,
        Icon::Play,
        Icon::Pause,
        Icon::Next,
    ];

    #[test]
    fn every_sprite_is_rectangular_and_fits_box() {
        for icon in ALL {
            let rows = icon.rows();
            assert_ne!(rows, &[] as &[&str]);
            let width = rows[0].len();
            assert!(width > 0);
            assert!(rows.iter().all(|row| row.len() == width));
            assert!(
                rows.iter()
                    .all(|row| row.bytes().all(|b| b == b'X' || b == b'.'))
            );
            #[allow(clippy::cast_precision_loss)]
            {
                assert!(width as f32 * icon.cell() <= BOX_WIDTH);
                assert!(rows.len() as f32 * icon.cell() <= BOX_HEIGHT);
            }
        }
    }
}

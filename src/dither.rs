//! Ordered (Bayer) dithering: the "ditherpunk" texture used wherever a
//! gradient would otherwise be drawn smoothly.

use crate::theme::DITHER_RAMP;
use gpui::{Bounds, IntoElement, Pixels, Styled, canvas, fill, point, px, rgb, size};
use std::cell::Cell;
use std::rc::Rc;

/// Standard 8x8 Bayer threshold matrix.
const BAYER8: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

/// The Bayer threshold at cell (`x`, `y`), strictly between 0 and 1.
pub fn threshold(x: usize, y: usize) -> f32 {
    (f32::from(BAYER8[y % 8][x % 8]) + 0.5) / 64.0
}

/// Picks a palette level (`0..levels`) for `value` at cell (`x`, `y`).
///
/// `value` is clamped to `0.0..=1.0`. Between two neighbouring levels, the
/// Bayer threshold at the cell decides which one this cell shows, so a run of
/// cells averages out to `value`.
// Levels and the fractional part are small and non-negative, so these casts
// cannot lose anything that matters.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub fn level(value: f32, x: usize, y: usize, levels: usize) -> usize {
    if levels < 2 {
        return 0;
    }

    let top = levels - 1;
    let scaled = value.clamp(0.0, 1.0) * top as f32;
    let lower = scaled.floor();

    let level = lower as usize + usize::from(scaled - lower > threshold(x, y));
    level.min(top)
}

const METER_COLUMNS: usize = 17;
const METER_ROWS: usize = 4;
const METER_CELL: f32 = 2.0;

/// A small dithered meter, filled from the left to `fill_to` (`0.0..=1.0`).
#[allow(clippy::cast_precision_loss)] // cell counts are tiny
pub fn meter(fill_to: f32) -> impl IntoElement {
    let fill_to = fill_to.clamp(0.0, 1.0);

    canvas(
        |_, _, _| (),
        move |bounds: Bounds<_>, (), window, _| {
            for row in 0..METER_ROWS {
                for column in 0..METER_COLUMNS {
                    let u = (column as f32 + 0.5) / METER_COLUMNS as f32;
                    let value = if u < fill_to {
                        0.62 + 0.30 * (u / fill_to)
                    } else {
                        0.12
                    };
                    let shade = DITHER_RAMP[level(value, column, row, DITHER_RAMP.len())];

                    let origin = point(
                        bounds.origin.x + px(column as f32 * METER_CELL),
                        bounds.origin.y + px(row as f32 * METER_CELL),
                    );
                    let cell = Bounds::new(origin, size(px(METER_CELL), px(METER_CELL)));
                    window.paint_quad(fill(cell, rgb(shade)));
                }
            }
        },
    )
    .w(px(METER_COLUMNS as f32 * METER_CELL))
    .h(px(METER_ROWS as f32 * METER_CELL))
}

/// A full-width dithered strip, filled from the left to `fill_to`.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)] // cell counts are tiny and non-negative
pub fn strip(fill_to: f32) -> impl IntoElement {
    let fill_to = fill_to.clamp(0.0, 1.0);

    canvas(
        |_, _, _| (),
        move |bounds: Bounds<_>, (), window, _| {
            let columns = (f32::from(bounds.size.width) / METER_CELL).floor().max(1.0) as usize;
            let rows = (f32::from(bounds.size.height) / METER_CELL)
                .floor()
                .max(1.0) as usize;

            for row in 0..rows {
                for column in 0..columns {
                    let u = (column as f32 + 0.5) / columns as f32;
                    let value = if u < fill_to { 0.55 + 0.35 * u } else { 0.1 };
                    let shade = DITHER_RAMP[level(value, column, row, DITHER_RAMP.len())];

                    let origin = point(
                        bounds.origin.x + px(column as f32 * METER_CELL),
                        bounds.origin.y + px(row as f32 * METER_CELL),
                    );
                    let cell = Bounds::new(origin, size(px(METER_CELL), px(METER_CELL)));
                    window.paint_quad(fill(cell, rgb(shade)));
                }
            }
        },
    )
    .w_full()
    .h(px(4.))
}

/// Paints `values` (row-major, `columns` wide, each `0.0..=1.0`) as dithered
/// cells of `cell` pixels.
#[allow(clippy::cast_precision_loss)] // cell counts are tiny
pub fn grid(columns: usize, values: Vec<f32>, cell: f32) -> impl IntoElement {
    let rows = values.len().checked_div(columns).unwrap_or(0);

    canvas(
        |_, _, _| (),
        move |bounds: Bounds<_>, (), window, _| {
            for (index, value) in values.iter().enumerate() {
                let (row, column) = (index / columns.max(1), index % columns.max(1));
                let shade = DITHER_RAMP[level(*value, column, row, DITHER_RAMP.len())];
                let origin = point(
                    bounds.origin.x + px(column as f32 * cell),
                    bounds.origin.y + px(row as f32 * cell),
                );
                window.paint_quad(fill(
                    Bounds::new(origin, size(px(cell), px(cell))),
                    rgb(shade),
                ));
            }
        },
    )
    .w(px(columns as f32 * cell))
    .h(px(rows as f32 * cell))
}

/// A full-width dithered slider filled to `fill_to`, with a bright handle.
/// Writes its painted bounds to `bounds_out` so drags can be mapped to it.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)] // cell counts are tiny and non-negative
pub fn slider(fill_to: f32, bounds_out: Rc<Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    let fill_to = fill_to.clamp(0.0, 1.0);

    canvas(
        move |bounds, _, _| bounds_out.set(Some(bounds)),
        move |bounds: Bounds<_>, (), window, _| {
            let columns = (f32::from(bounds.size.width) / METER_CELL).floor().max(1.0) as usize;
            let rows = (f32::from(bounds.size.height) / METER_CELL)
                .floor()
                .max(1.0) as usize;
            let handle = (fill_to * columns as f32) as usize;

            for row in 0..rows {
                for column in 0..columns {
                    let u = (column as f32 + 0.5) / columns as f32;
                    let value = if column == handle.min(columns - 1) {
                        1.0
                    } else if u < fill_to {
                        0.55 + 0.38 * (u / fill_to)
                    } else {
                        0.1
                    };
                    let shade = DITHER_RAMP[level(value, column, row, DITHER_RAMP.len())];
                    let origin = point(
                        bounds.origin.x + px(column as f32 * METER_CELL),
                        bounds.origin.y + px(row as f32 * METER_CELL),
                    );
                    let cell = Bounds::new(origin, size(px(METER_CELL), px(METER_CELL)));
                    window.paint_quad(fill(cell, rgb(shade)));
                }
            }
        },
    )
    .w_full()
    .h(px(12.))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells() -> impl Iterator<Item = (usize, usize)> {
        (0..8).flat_map(|y| (0..8).map(move |x| (x, y)))
    }

    #[test]
    fn zero_is_bottom_level_everywhere() {
        assert!(cells().all(|(x, y)| level(0.0, x, y, 6) == 0));
    }

    #[test]
    fn one_is_top_level_everywhere() {
        assert!(cells().all(|(x, y)| level(1.0, x, y, 6) == 5));
    }

    #[test]
    fn value_k_over_64_lights_exactly_k_cells() {
        // Pins BAYER8 as a permutation of 0..64 and the strict threshold.
        for k in 0..=64_u8 {
            let value = f32::from(k) / 64.0;
            let lit = cells().filter(|&(x, y)| level(value, x, y, 2) == 1).count();
            assert_eq!(lit, usize::from(k));
        }
    }

    #[test]
    fn fewer_than_two_levels_is_always_zero() {
        assert_eq!(level(0.9, 1, 1, 1), 0);
        assert_eq!(level(0.9, 1, 1, 0), 0);
    }

    #[test]
    fn never_decreases_as_value_rises() {
        for (x, y) in cells() {
            let levels: Vec<_> = (0..=100_u8)
                .map(|step| level(f32::from(step) / 100.0, x, y, 6))
                .collect();
            assert!(levels.windows(2).all(|pair| pair[0] <= pair[1]));
        }
    }

    #[test]
    fn clamps_out_of_range_values() {
        assert_eq!(level(-1.0, 3, 5, 6), 0);
        assert_eq!(level(2.0, 3, 5, 6), 5);
    }

    #[test]
    fn pattern_repeats_every_eight_cells() {
        for (x, y) in cells() {
            assert_eq!(level(0.37, x, y, 6), level(0.37, x + 8, y + 16, 6));
        }
    }
}

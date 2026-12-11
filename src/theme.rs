//! Solai's Dusk dark palette and the bar's fixed metrics.
//!
//! Plain constants for now; configurable themes arrive with wallpaper
//! theming. Colours are hex values for `gpui::rgb`.

// The whole palette is kept together on purpose; panels will use the rest.
#![allow(dead_code)]

pub const CANVAS: u32 = 0x0014_1316;
pub const PANEL: u32 = 0x0025_2427;
pub const RAISED: u32 = 0x0037_3639;
/// Quiet hairline for internal rules and dividers (~12% contrast on canvas).
pub const HAIRLINE: u32 = 0x002c_2b2f;
pub const BORDER: u32 = 0x004a_494c;
pub const STRONG: u32 = 0x0088_878a;
pub const TEXT: u32 = 0x00cb_cace;
pub const EMPHASIS: u32 = 0x00e3_e2e6;
pub const MUTED: u32 = 0x009e_9da0;
pub const ACCENT: u32 = 0x00a1_94d8;
pub const HIGHLIGHT: u32 = 0x00e7_daff;
pub const SUPPORT: u32 = 0x00e1_9fd4;
pub const DANGER: u32 = 0x00ff_9285;

/// Levels used by ordered dithering, darkest first: the canvas, three
/// accent-tinted steps, the accent, and its highlight.
pub const DITHER_RAMP: [u32; 6] = [
    0x0014_1316,
    0x0025_222d,
    0x0048_4359,
    0x005a_5477,
    0x00a1_94d8,
    0x00e7_daff,
];

pub const MONO_FONT: &str = "Aporetic Sans Mono";
/// Body text until Sora is bundled.
pub const SANS_FONT: &str = "Aporetic Sans";

pub const BAR_HEIGHT: f32 = 32.0;

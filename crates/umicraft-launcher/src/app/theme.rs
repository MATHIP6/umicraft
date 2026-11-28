// SPDX-License-Identifier: MIT OR Apache-2.0

//! The design tokens of the launcher window
//! (`docs/tasks/launcher/design-implementation.md` §3). No other module writes
//! a colour or a text size.

use eframe::egui::{Color32, FontFamily, FontId};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied_const(r, g, b, a)
}

// Backgrounds and text.
pub const BG_WINDOW: Color32 = rgb(0x0E, 0x0E, 0x11);
pub const CONTROL_BG: Color32 = rgb(0x16, 0x15, 0x18);
pub const CONTROL_HOVER: Color32 = rgb(0x24, 0x23, 0x27);
pub const CONTROL_PRESSED: Color32 = rgb(0x1C, 0x1B, 0x1F);
pub const MENU_BG: Color32 = rgb(0x18, 0x17, 0x1B);
pub const BORDER: Color32 = rgb(0x2E, 0x2D, 0x33);
pub const BORDER_HOVER: Color32 = rgb(0x3A, 0x39, 0x40);
pub const TEXT: Color32 = rgb(0xF5, 0xF7, 0xFA);
pub const TEXT_CONTROL: Color32 = rgb(0xE5, 0xE5, 0xE8);
pub const TEXT_SECONDARY: Color32 = rgb(0xB3, 0xBA, 0xCC);
pub const TEXT_MUTED: Color32 = rgb(0x8A, 0x8A, 0x93);

// Accent.
pub const ACCENT: Color32 = rgb(0x7C, 0x3A, 0xED);
pub const ACCENT_HOVER: Color32 = rgb(0x8B, 0x4D, 0xF5);
pub const ACCENT_PRESSED: Color32 = rgb(0x6D, 0x28, 0xD9);
pub const ACCENT_HIGHLIGHT: Color32 = rgba(255, 255, 255, 31);
pub const PROGRESS_FILL: Color32 = rgb(0x8B, 0x5C, 0xF6);
pub const PROGRESS_TRACK: Color32 = rgb(0x1F, 0x1E, 0x23);
pub const LINK: Color32 = rgb(0xB7, 0x8B, 0xFF);
pub const LINK_HOVER: Color32 = rgb(0xD2, 0xB6, 0xFF);
pub const SPINNER: Color32 = rgb(0xA6, 0x6C, 0xFF);
pub const FOCUS_RING: Color32 = rgb(0xA6, 0x6C, 0xFF);
pub const WHITE: Color32 = rgb(0xFF, 0xFF, 0xFF);

// Warnings.
pub const WARN_TEXT: Color32 = rgb(0xFC, 0xC2, 0x7A);
pub const WARN_ICON: Color32 = rgb(0xF5, 0x9E, 0x0B);
pub const WARN_BG: Color32 = rgba(245, 158, 11, 18);
pub const WARN_BORDER: Color32 = rgba(245, 158, 11, 66);

// Errors.
pub const ERR_TEXT: Color32 = rgb(0xFC, 0xA5, 0xA5);
pub const ERR_ICON: Color32 = rgb(0xF8, 0x71, 0x71);
pub const ERR_BG: Color32 = rgba(239, 68, 68, 20);
pub const ERR_BORDER: Color32 = rgba(239, 68, 68, 77);

// The downgrade choice.
pub const CHOICE_BG: Color32 = rgba(124, 58, 237, 26);
pub const CHOICE_BORDER: Color32 = rgba(166, 108, 255, 82);

// Channels: dot and note.
pub const STABLE_DOT: Color32 = rgb(0xA6, 0x6C, 0xFF);
pub const BETA_DOT: Color32 = rgb(0xF5, 0xB8, 0x4B);
pub const BETA_NOTE: Color32 = rgb(0xF2, 0xC4, 0x6D);
pub const NIGHTLY_DOT: Color32 = rgb(0xFB, 0x71, 0x85);
pub const NIGHTLY_NOTE: Color32 = rgb(0xF5, 0x9A, 0xA6);

pub const MENU_SHADOW: Color32 = rgba(0, 0, 0, 140);
pub const WATERMARK: Color32 = rgba(255, 255, 255, 11);

pub const DISABLED_OPACITY: f32 = 0.40;
/// The colour fade of every control, in seconds.
pub const FADE: f32 = 0.12;

// Radii.
pub const RADIUS_CONTROL: u8 = 8;
pub const RADIUS_MENU: u8 = 10;
pub const RADIUS_MENU_ITEM: u8 = 7;
pub const RADIUS_PROGRESS: u8 = 3;

/// The window's inner size, fixed.
pub const WINDOW_SIZE: [f32; 2] = [600.0, 380.0];
/// The left and right edges of the content.
pub const LEFT: f32 = 24.0;
pub const RIGHT: f32 = 576.0;

/// The name of the semibold family; the proportional family is Inter Regular.
pub const SEMIBOLD: &str = "semibold";

/// Inter Regular at `size`.
pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Inter SemiBold at `size`.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

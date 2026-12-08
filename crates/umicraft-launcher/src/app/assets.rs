// SPDX-License-Identifier: MIT OR Apache-2.0

//! The embedded fonts and images (`assets/SOURCES.md`).
//!
//! The images are white SVGs, rasterized by `egui_extras` at the screen's
//! scale and tinted when drawn.

use std::sync::Arc;

use eframe::egui::{self, include_image, FontData, FontDefinitions, FontFamily, ImageSource};

use super::theme::SEMIBOLD;

/// The logo, white on transparent, cropped to its drawing.
pub const MARK: ImageSource<'static> = include_image!("../../assets/umicraft-mark.svg");
/// The logo's height over its width (`viewBox` 995 x 895).
pub const MARK_RATIO: f32 = 895.0 / 995.0;

pub const CHEVRON_DOWN: ImageSource<'static> =
    include_image!("../../assets/icons/chevron-down.svg");
pub const CHEVRON_UP: ImageSource<'static> = include_image!("../../assets/icons/chevron-up.svg");
pub const CHECK: ImageSource<'static> = include_image!("../../assets/icons/check.svg");
pub const WARNING: ImageSource<'static> = include_image!("../../assets/icons/warning.svg");
pub const ERROR: ImageSource<'static> = include_image!("../../assets/icons/error.svg");
pub const INFO: ImageSource<'static> = include_image!("../../assets/icons/info.svg");
pub const EXTERNAL: ImageSource<'static> = include_image!("../../assets/icons/external.svg");
pub const PLAY: ImageSource<'static> = include_image!("../../assets/icons/play.svg");
pub const RETRY: ImageSource<'static> = include_image!("../../assets/icons/retry.svg");

/// The application icon, 256 px (`assets/app-icon.svg` rasterized). The
/// executable's icon is `assets/app-icon.ico`, linked by `build.rs`.
const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/app-icon.png");

const INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

/// Installs the fonts and the SVG loader. `epaint`'s own fonts stay out
/// (ADR-0099): the proportional and monospace families are Inter Regular, the
/// `semibold` family Inter SemiBold.
pub fn install(ctx: &egui::Context) {
    egui_extras::install_image_loaders(ctx);
    let mut fonts = FontDefinitions::empty();
    let regular = "inter-regular".to_owned();
    let semibold = "inter-semibold".to_owned();
    fonts.font_data.insert(
        regular.clone(),
        Arc::new(FontData::from_static(INTER_REGULAR)),
    );
    fonts.font_data.insert(
        semibold.clone(),
        Arc::new(FontData::from_static(
            umicraft_assets::client_pack::brand_font_ttf(),
        )),
    );
    fonts
        .families
        .insert(FontFamily::Proportional, vec![regular.clone()]);
    fonts.families.insert(FontFamily::Monospace, vec![regular]);
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), vec![semibold]);
    ctx.set_fonts(fonts);
}

/// The window's icon (title bar, taskbar, Alt-Tab).
///
/// The PNG is embedded and checked by a test; should it ever fail to decode,
/// the window has no icon rather than no window.
pub fn window_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(APP_ICON_PNG).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_icon_decodes_at_256_px() {
        let icon = eframe::icon_data::from_png_bytes(APP_ICON_PNG).expect("embedded PNG");
        assert_eq!((icon.width, icon.height), (256, 256));
    }
}

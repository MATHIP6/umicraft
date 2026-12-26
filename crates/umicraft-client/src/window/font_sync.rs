// SPDX-License-Identifier: MIT OR Apache-2.0

//! Keeps the renderer's UI font in step with the theme and the GUI scale.

use std::sync::Arc;

use umicraft_ui::{gui_scale, set_unicode_font};

use super::App;
use crate::resources::theme_font::{self, FontChoice, FontGrid};
use crate::resources::ui_font;

impl App {
    /// Installs the font the active theme wants at the current GUI scale, with
    /// the Unicode pages in front when the option or the language asks for
    /// them (`Minecraft.isUnicode`).
    ///
    /// A swap uploads one atlas, so it only happens when one of these
    /// changes. A theme font that cannot be built keeps the game
    /// font for that choice instead of retrying every frame.
    pub(super) fn sync_ui_font(&mut self, width: u32, height: u32) {
        let unicode = self.options.language.force_unicode_font || self.lang.needs_unicode_font();
        set_unicode_font(unicode);
        let skin = self.options.menu.theme().theme().font;
        let wanted = FontChoice {
            grid: FontGrid::for_skin(skin, gui_scale(width, height)),
            unicode,
        };
        if wanted == self.assets.font_choice {
            return;
        }
        let atlas = match wanted.grid {
            FontGrid::Game => self.assets.font.atlas.clone(),
            FontGrid::Hd(cell) => theme_font::hd_atlas(cell, self.assets.font.unicode.as_deref())
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "theme font unavailable; keeping the game font");
                    self.assets.font.atlas.clone()
                }),
        };
        let atlas = if unicode {
            atlas.forced_unicode()
        } else {
            atlas
        };
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        match ui_font::install(renderer, &atlas) {
            Ok(installed) => {
                self.assets.ui_atlas = Some(Arc::new(installed.atlas));
                self.hud_cache.invalidate();
            }
            Err(error) => tracing::warn!(%error, "could not install the theme font"),
        }
        self.assets.font_choice = wanted;
    }
}

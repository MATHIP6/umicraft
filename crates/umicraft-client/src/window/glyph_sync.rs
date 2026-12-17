// SPDX-License-Identifier: MIT OR Apache-2.0

//! Keeps the inline glyph sets of the external mods (API 1.9, ADR-0112) in the
//! UI font and their images on the GPU.

use std::sync::Arc;

use umicraft_modhost::{GlyphSet, LooksStamp};
use umicraft_ui::{FontAtlas, InlineGlyphs, InlineImage, InlineSet};

use super::App;
use crate::mods::external::ExternalMods;

/// What the client last took from the host and gave the font.
#[derive(Debug, Default)]
pub(in crate::window) struct GlyphSync {
    stamp: LooksStamp,
    /// The sets in the font's form.
    glyphs: InlineGlyphs,
    /// The atlas they were given to: a new UI font starts without sets.
    given_to: Option<*const FontAtlas>,
}

/// The font's form of the host's sets.
fn inline_glyphs(sets: &[Arc<GlyphSet>]) -> InlineGlyphs {
    InlineGlyphs::new(
        sets.iter()
            .map(|set| {
                let images = set
                    .images
                    .iter()
                    .map(|image| InlineImage {
                        width: image.width,
                        height: image.height,
                        cell: image.cell,
                        glyph: image.glyph,
                    })
                    .collect();
                InlineSet::new(
                    set.marker,
                    images,
                    set.glyphs
                        .iter()
                        .map(|(sequence, cell)| (&**sequence, *cell)),
                    (set.glyph_size, set.advance, set.offset),
                )
            })
            .collect(),
    )
}

impl App {
    /// Takes the external mods' glyph sets when one changed or a mod was
    /// switched: their images go to the renderer and the sets to the UI font.
    /// Gives them again to a UI font installed since. Cheap without a change.
    pub(super) fn sync_glyph_sets(&mut self) {
        let host = self.external_mods.as_ref().and_then(ExternalMods::host);
        let sync = &mut self.assets.glyph_sync;
        let mut changed = false;
        if let Some(sets) = host.and_then(|host| host.glyph_sets(&mut sync.stamp)) {
            if let Some(renderer) = self.renderer.as_mut() {
                let images: Vec<Vec<(u32, u32, &[u8])>> = sets
                    .iter()
                    .map(|set| {
                        set.images
                            .iter()
                            .map(|image| (image.width, image.height, &*image.rgba))
                            .collect()
                    })
                    .collect();
                renderer.set_inline_glyph_images(&images);
            }
            sync.glyphs = inline_glyphs(&sets);
            changed = true;
        }
        let Some(atlas) = self.assets.ui_atlas.as_ref() else {
            return;
        };
        let current = Arc::as_ptr(atlas);
        if changed || sync.given_to != Some(current) {
            atlas.set_inline_glyphs(sync.glyphs.clone());
            sync.given_to = Some(current);
            self.hud_cache.invalidate();
        }
    }
}

#[cfg(test)]
mod tests {
    use umicraft_modhost::{GlyphImage, GlyphSetParts};

    use super::*;

    #[test]
    fn a_host_set_becomes_a_font_set() {
        let set = GlyphSetParts {
            marker: 0xEEEE,
            images: vec![GlyphImage {
                width: 32,
                height: 16,
                cell: 16,
                glyph: 16,
                rgba: vec![0; 32 * 16 * 4].into(),
            }],
            glyphs: vec![("😀".into(), 1)],
            glyph_size: 8.0,
            advance: 9.0,
            offset: [0.0, -0.5],
        }
        .validate("plsp".parse().unwrap())
        .unwrap();
        let glyphs = inline_glyphs(&[Arc::new(set)]);
        let text = glyphs.substitute("\u{EEEE}😀");
        let found = glyphs.locate(text.chars().next().unwrap()).unwrap();
        assert_eq!(found.set.uv(0, found.glyph), Some([0.5, 0.0, 1.0, 1.0]));
        assert_eq!(found.set.offset, [0.0, -0.5]);
    }
}

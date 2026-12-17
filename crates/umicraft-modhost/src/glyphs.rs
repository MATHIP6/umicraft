// SPDX-License-Identifier: MIT OR Apache-2.0

//! Inline glyph sets (API 1.9, ADR-0112): what a mod gave, validated and copied,
//! and the sets of the enabled mods the client draws.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use umicraft_modapi_sys::{
    UmiStatus, UMI_GLYPH_MAX_GLYPHS, UMI_GLYPH_MAX_IMAGES, UMI_GLYPH_MAX_IMAGE_SIDE,
    UMI_GLYPH_MAX_PIXEL_BYTES, UMI_GLYPH_MAX_SEQUENCE_BYTES,
};

use crate::context::ModContext;
use crate::manifest::ModId;

/// Most sets drawn at once: plane 15 holds four ranges of
/// [`UMI_GLYPH_MAX_GLYPHS`] internal characters.
pub const MAX_GLYPH_SETS: usize = 4;
/// Largest glyph side and advance, in text units.
pub const MAX_GLYPH_SIZE: f32 = 64.0;
/// Largest offset of a glyph from the pen, in text units.
pub const MAX_GLYPH_OFFSET: f32 = 16.0;

/// One atlas of a set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Side of a cell, in pixels.
    pub cell: u32,
    /// Side of a glyph in the top left of its cell, in pixels.
    pub glyph: u32,
    /// `width * height * 4` bytes of straight-alpha RGBA.
    pub rgba: Box<[u8]>,
}

impl GlyphImage {
    /// The number of cells of the grid.
    #[must_use]
    pub fn cells(&self) -> u64 {
        u64::from(self.width / self.cell) * u64::from(self.height / self.cell)
    }
}

/// A mod's inline glyph set, validated.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphSet {
    /// The mod that gave it.
    pub owner: ModId,
    /// The character that introduces a glyph.
    pub marker: char,
    /// The atlases, at least one.
    pub images: Vec<GlyphImage>,
    /// Each sequence and its cell, in the mod's order.
    pub glyphs: Vec<(Box<str>, u32)>,
    /// Side the glyph is drawn at, in text units.
    pub glyph_size: f32,
    /// How far the pen moves past a glyph, in text units.
    pub advance: f32,
    /// Offset of the glyph from the pen and the top of the line, in text units.
    pub offset: [f32; 2],
}

/// Whether `c` is accepted as a marker: private use, outside plane 15.
#[must_use]
pub fn is_marker(c: char) -> bool {
    matches!(c, '\u{E000}'..='\u{F8FF}' | '\u{100000}'..='\u{10FFFD}')
}

/// Whether `c` is in plane 15, which the text layout keeps for itself.
#[must_use]
pub fn is_plane_15(c: char) -> bool {
    ('\u{F0000}'..='\u{FFFFF}').contains(&c)
}

/// What a set is made of before validation: the metrics and the copied images
/// and sequences.
#[derive(Debug, Clone)]
pub struct GlyphSetParts {
    /// The raw marker.
    pub marker: u32,
    /// The images.
    pub images: Vec<GlyphImage>,
    /// Each sequence and its cell.
    pub glyphs: Vec<(Box<str>, u32)>,
    /// See [`GlyphSet::glyph_size`].
    pub glyph_size: f32,
    /// See [`GlyphSet::advance`].
    pub advance: f32,
    /// See [`GlyphSet::offset`].
    pub offset: [f32; 2],
}

impl GlyphSetParts {
    /// The set, or `None` when a part breaks a rule of ADR-0112.
    #[must_use]
    pub fn validate(self, owner: ModId) -> Option<GlyphSet> {
        let marker = char::from_u32(self.marker).filter(|&c| is_marker(c))?;
        let metrics_ok = self.glyph_size > 0.0
            && self.glyph_size <= MAX_GLYPH_SIZE
            && (0.0..=MAX_GLYPH_SIZE).contains(&self.advance)
            && self
                .offset
                .iter()
                .all(|o| (-MAX_GLYPH_OFFSET..=MAX_GLYPH_OFFSET).contains(o));
        let counts_ok = (1..=UMI_GLYPH_MAX_IMAGES as usize).contains(&self.images.len())
            && (1..=UMI_GLYPH_MAX_GLYPHS as usize).contains(&self.glyphs.len());
        if !metrics_ok || !counts_ok {
            return None;
        }
        let mut pixel_bytes = 0usize;
        for image in &self.images {
            let side = 1..=UMI_GLYPH_MAX_IMAGE_SIDE;
            let fits = side.contains(&image.width)
                && side.contains(&image.height)
                && image.cell >= 1
                && image.cell <= image.width.min(image.height)
                && (1..=image.cell).contains(&image.glyph)
                && image.rgba.len() == image.width as usize * image.height as usize * 4;
            if !fits {
                return None;
            }
            pixel_bytes += image.rgba.len();
        }
        if pixel_bytes > UMI_GLYPH_MAX_PIXEL_BYTES {
            return None;
        }
        let cells = self.images.iter().map(GlyphImage::cells).min()?;
        let glyphs_ok = self.glyphs.iter().all(|(sequence, cell)| {
            !sequence.is_empty()
                && sequence.len() <= UMI_GLYPH_MAX_SEQUENCE_BYTES
                && u64::from(*cell) < cells
                && sequence
                    .chars()
                    .all(|c| !c.is_control() && c != marker && !is_plane_15(c))
        });
        glyphs_ok.then_some(GlyphSet {
            owner,
            marker,
            images: self.images,
            glyphs: self.glyphs,
            glyph_size: self.glyph_size,
            advance: self.advance,
            offset: self.offset,
        })
    }
}

/// The set one mod gave.
#[derive(Debug, Default)]
pub(crate) struct ModGlyphs(Mutex<Option<Arc<GlyphSet>>>);

impl ModGlyphs {
    fn lock(&self) -> MutexGuard<'_, Option<Arc<GlyphSet>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn get(&self) -> Option<Arc<GlyphSet>> {
        self.lock().clone()
    }
}

impl ModContext {
    /// Replaces the mod's glyph set, or removes it for `None`.
    ///
    /// `DENIED` once the mod has failed; callable during `init` and from any
    /// thread. The parts are validated by the caller ([`GlyphSetParts::validate`]).
    pub fn set_glyph_set(&self, set: Option<GlyphSet>) -> UmiStatus {
        if self.is_failed() {
            return UmiStatus::DENIED;
        }
        *self.glyphs.lock() = set.map(Arc::new);
        self.shared.bump_glyphs();
        UmiStatus::OK
    }
}

/// The sets to draw, from the sets of the enabled mods in load order: a later
/// set wins its marker, then the first [`MAX_GLYPH_SETS`] are kept.
#[must_use]
pub fn merge_glyph_sets(sets: impl IntoIterator<Item = Arc<GlyphSet>>) -> Vec<Arc<GlyphSet>> {
    let mut merged: Vec<Arc<GlyphSet>> = Vec::new();
    for set in sets {
        match merged.iter_mut().find(|kept| kept.marker == set.marker) {
            Some(kept) => *kept = set,
            None => merged.push(set),
        }
    }
    merged.truncate(MAX_GLYPH_SETS);
    merged
}

#[cfg(test)]
mod tests {
    use std::mem::size_of;

    use super::*;

    fn image(width: u32, height: u32, cell: u32) -> GlyphImage {
        GlyphImage {
            width,
            height,
            cell,
            glyph: cell,
            rgba: vec![0; (width * height * 4) as usize].into(),
        }
    }

    fn parts() -> GlyphSetParts {
        GlyphSetParts {
            marker: 0xEEEE,
            images: vec![image(32, 16, 16), image(64, 32, 32)],
            glyphs: vec![("😀".into(), 0), ("👋🏽".into(), 1)],
            glyph_size: 8.0,
            advance: 9.0,
            offset: [0.0, -0.5],
        }
    }

    fn owner() -> ModId {
        "plsp".parse().unwrap()
    }

    #[test]
    fn a_good_set_is_kept_whole() {
        let set = parts().validate(owner()).unwrap();
        assert_eq!(set.marker, '\u{EEEE}');
        assert_eq!(set.glyphs.len(), 2);
        assert_eq!(set.images[1].cells(), 2);
    }

    #[test]
    fn markers_must_be_private_use_outside_plane_15() {
        for (marker, ok) in [
            (0xEEEE, true),
            (0xE000, true),
            (0x10_FFFD, true),
            (0x41, false),
            (0xF_0000, false),
            (0xD800, false),
            (0x11_0000, false),
        ] {
            let set = GlyphSetParts { marker, ..parts() }.validate(owner());
            assert_eq!(set.is_some(), ok, "{marker:#x}");
        }
    }

    #[test]
    fn bad_metrics_images_and_glyphs_are_refused() {
        let refused: [fn(&mut GlyphSetParts); 12] = [
            |p| p.glyph_size = 0.0,
            |p| p.glyph_size = f32::NAN,
            |p| p.advance = 65.0,
            |p| p.offset = [17.0, 0.0],
            |p| p.images.clear(),
            |p| p.images = vec![image(16, 16, 16); 5],
            |p| p.images[0].glyph = 17,
            |p| p.images[0].rgba = vec![0; 3].into(),
            // Cell 1 does not exist in a one-cell image.
            |p| p.images[0] = image(16, 16, 16),
            |p| p.glyphs.push(("".into(), 0)),
            |p| p.glyphs.push(("a\u{EEEE}".into(), 0)),
            |p| p.glyphs.push(("\u{F0001}".into(), 0)),
        ];
        for (index, break_it) in refused.iter().enumerate() {
            let mut parts = parts();
            break_it(&mut parts);
            assert!(parts.validate(owner()).is_none(), "case {index}");
        }
    }

    #[test]
    fn too_many_pixels_are_refused() {
        let mut parts = parts();
        parts.images = vec![image(4096, 4096, 16), image(4096, 2064, 16)];
        assert!(parts.validate(owner()).is_none());
    }

    #[test]
    fn the_host_function_copies_checks_and_removes_a_set() {
        use umicraft_modapi_sys::{UmiGlyph, UmiGlyphImage, UmiGlyphSet, UmiStr};

        use crate::ffi::{handle_of, host_table};
        use crate::manifest::Permissions;

        let shared = Arc::default();
        let cx = ModContext::with_shared(owner(), Permissions::default(), Arc::clone(&shared));
        let host = host_table();
        let me = handle_of(&cx);
        let pixels = vec![7u8; 32 * 16 * 4];
        let images = [UmiGlyphImage {
            rgba: pixels.as_ptr(),
            width: 32,
            height: 16,
            cell: 16,
            glyph: 16,
        }];
        let wave = "👋";
        let glyphs = [UmiGlyph {
            sequence: UmiStr {
                ptr: wave.as_ptr(),
                len: wave.len(),
            },
            cell: 1,
        }];
        let mut set = UmiGlyphSet {
            size: size_of::<UmiGlyphSet>() as u32,
            marker: 0xEEEE,
            images: images.as_ptr(),
            glyphs: glyphs.as_ptr(),
            image_count: 1,
            glyph_count: 1,
            glyph_size: 8.0,
            advance: 9.0,
            offset: [0.0, 0.0],
        };
        // Before `init` returns: accepted.
        assert_eq!((host.glyph_set)(me, &set), UmiStatus::OK);
        let stored = cx.glyphs.get().unwrap();
        assert_eq!(stored.glyphs, [(Box::from(wave), 1)]);
        assert_eq!(&*stored.images[0].rgba, &pixels[..]);
        assert_eq!(shared.glyphs_generation(), 1);

        set.size = 40;
        assert_eq!((host.glyph_set)(me, &set), UmiStatus::INVALID_ARGUMENT);
        set.size = size_of::<UmiGlyphSet>() as u32;
        set.glyph_count = 0;
        assert_eq!((host.glyph_set)(me, &set), UmiStatus::INVALID_ARGUMENT);
        set.glyph_count = 1;
        set.marker = u32::from('a');
        assert_eq!((host.glyph_set)(me, &set), UmiStatus::INVALID_ARGUMENT);
        // A refused set leaves the one before.
        assert!(cx.glyphs.get().is_some());

        assert_eq!((host.glyph_set)(me, core::ptr::null()), UmiStatus::OK);
        assert!(cx.glyphs.get().is_none());
        cx.fail("test");
        assert_eq!((host.glyph_set)(me, core::ptr::null()), UmiStatus::DENIED);
    }

    #[test]
    fn a_later_set_wins_its_marker_and_four_are_kept() {
        let set = |owner: &str, marker: char| {
            Arc::new(GlyphSet {
                owner: owner.parse().unwrap(),
                marker,
                ..parts().validate(self::owner()).unwrap()
            })
        };
        let merged = merge_glyph_sets([
            set("a", '\u{E001}'),
            set("b", '\u{E002}'),
            set("c", '\u{E001}'),
            set("d", '\u{E003}'),
            set("e", '\u{E004}'),
            set("f", '\u{E005}'),
        ]);
        let owners: Vec<&str> = merged.iter().map(|s| s.owner.as_str()).collect();
        assert_eq!(owners, ["c", "b", "d", "e"]);
    }
}

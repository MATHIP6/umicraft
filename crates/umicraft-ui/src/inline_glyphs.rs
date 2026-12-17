// SPDX-License-Identifier: MIT OR Apache-2.0

//! Inline glyphs (ADR-0112): colour images a mod draws in text in place of its
//! marker and a sequence.
//!
//! [`InlineGlyphs::substitute`] turns every marker and known sequence into one
//! character of plane 15 (`U+F0000 + set * 16 384 + glyph`). The game font
//! measures that character with the set's advance ([`FontAtlas::advance`]), so
//! code that lays text out character by character counts a glyph as one
//! character; the renderer draws it from the set's images
//! ([`InlineGlyphs::locate`]). Substituting is idempotent: an internal
//! character is kept, so text can be substituted to be wrapped and again to be
//! drawn. It borrows the text when it holds no marker.
//!
//! [`FontAtlas::advance`]: crate::FontAtlas::advance

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

/// The first internal character.
const PLANE_15: u32 = 0xF_0000;
/// Internal characters per set.
pub const SET_GLYPHS: u32 = 16_384;
/// Most sets.
pub const MAX_SETS: usize = 4;
/// U+FE0F VARIATION SELECTOR-16, ignored when sequences are matched.
const EMOJI_PRESENTATION: char = '\u{FE0F}';

/// Whether `c` is in plane 15, the internal characters' plane.
#[must_use]
pub fn is_internal(c: char) -> bool {
    (PLANE_15..PLANE_15 + 0x1_0000).contains(&u32::from(c))
}

/// The layout of one image of a set (its pixels go to the renderer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Side of a cell in pixels.
    pub cell: u32,
    /// Side of a glyph in the top left of its cell, in pixels.
    pub glyph: u32,
}

/// One set: its marker, sequences, images and metrics.
#[derive(Debug, Clone, PartialEq)]
pub struct InlineSet {
    marker: char,
    images: Vec<InlineImage>,
    /// By glyph index: the cell.
    cells: Vec<u32>,
    /// Sequence without U+FE0F → glyph index.
    lookup: HashMap<String, u32>,
    /// Most chars of a key of `lookup`.
    longest: usize,
    /// Side the glyph is drawn at, in text units.
    pub glyph_size: f32,
    /// How far the pen moves past a glyph, in text units.
    pub advance: f32,
    /// Offset of the glyph from the pen and the top of the line, in text units.
    pub offset: [f32; 2],
}

impl InlineSet {
    /// A set from validated parts (ADR-0112): `glyphs` are each a sequence and
    /// its cell, the first of equal sequences winning. Glyphs past
    /// [`SET_GLYPHS`] are ignored.
    #[must_use]
    pub fn new<'a>(
        marker: char,
        images: Vec<InlineImage>,
        glyphs: impl IntoIterator<Item = (&'a str, u32)>,
        (glyph_size, advance, offset): (f32, f32, [f32; 2]),
    ) -> Self {
        let mut set = Self {
            marker,
            images,
            cells: Vec::new(),
            lookup: HashMap::new(),
            longest: 0,
            glyph_size,
            advance,
            offset,
        };
        for (index, (sequence, cell)) in glyphs.into_iter().take(SET_GLYPHS as usize).enumerate() {
            set.cells.push(cell);
            let key: String = sequence
                .chars()
                .filter(|&c| c != EMOJI_PRESENTATION)
                .collect();
            if key.is_empty() {
                continue;
            }
            set.longest = set.longest.max(key.chars().count());
            set.lookup.entry(key).or_insert(index as u32);
        }
        set
    }

    /// The marker.
    #[must_use]
    pub fn marker(&self) -> char {
        self.marker
    }

    /// The images' layouts.
    #[must_use]
    pub fn images(&self) -> &[InlineImage] {
        &self.images
    }

    /// The longest sequence at the start of `text`: its glyph index and length
    /// in bytes, a trailing U+FE0F included.
    #[must_use]
    pub fn match_at(&self, text: &str) -> Option<(u32, usize)> {
        let mut key = String::new();
        let mut keyed = 0;
        let mut best = None;
        for (at, c) in text.char_indices() {
            if c == EMOJI_PRESENTATION {
                if keyed == 0 {
                    break;
                }
            } else {
                if keyed == self.longest {
                    break;
                }
                key.push(c);
                keyed += 1;
            }
            if let Some(&glyph) = self.lookup.get(&key) {
                best = Some((glyph, at + c.len_utf8()));
            }
        }
        best
    }

    /// The image to draw a glyph `pixels` physical pixels high from: the
    /// smallest whose glyph is at least that large, else the largest.
    #[must_use]
    pub fn pick_image(&self, pixels: f32) -> usize {
        let mut by_size: Vec<usize> = (0..self.images.len()).collect();
        by_size.sort_by_key(|&i| self.images[i].glyph);
        by_size
            .iter()
            .copied()
            .find(|&i| self.images[i].glyph as f32 >= pixels)
            .or_else(|| by_size.last().copied())
            .unwrap_or(0)
    }

    /// The normalised `[u_min, v_min, u_max, v_max]` of glyph `glyph` in
    /// image `image`, `None` for an unknown glyph or image or a cell outside it.
    #[must_use]
    pub fn uv(&self, image: usize, glyph: u32) -> Option<[f32; 4]> {
        let layout = self.images.get(image)?;
        let cell = *self.cells.get(glyph as usize)?;
        let columns = layout.width.checked_div(layout.cell).filter(|&c| c > 0)?;
        let (x, y) = (cell % columns * layout.cell, cell / columns * layout.cell);
        if y + layout.glyph > layout.height {
            return None;
        }
        let (w, h) = (layout.width as f32, layout.height as f32);
        Some([
            x as f32 / w,
            y as f32 / h,
            (x + layout.glyph) as f32 / w,
            (y + layout.glyph) as f32 / h,
        ])
    }
}

/// An internal character resolved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InlineGlyph<'a> {
    /// The index of its set, `0..MAX_SETS`.
    pub set_index: usize,
    /// Its set.
    pub set: &'a InlineSet,
    /// Its glyph index in the set.
    pub glyph: u32,
}

/// The sets in use, at most [`MAX_SETS`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InlineGlyphs {
    sets: Vec<InlineSet>,
}

impl InlineGlyphs {
    /// The sets, the first [`MAX_SETS`] kept.
    #[must_use]
    pub fn new(mut sets: Vec<InlineSet>) -> Self {
        sets.truncate(MAX_SETS);
        Self { sets }
    }

    /// The sets.
    #[must_use]
    pub fn sets(&self) -> &[InlineSet] {
        &self.sets
    }

    /// Whether no set is in use.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    /// `text` with every marker and known sequence as one internal character.
    /// Borrowed when it holds no marker; the text unchanged without sets.
    #[must_use]
    pub fn substitute<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if !text
            .chars()
            .any(|c| self.sets.iter().any(|s| s.marker == c))
        {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            rest = &rest[c.len_utf8()..];
            let found = self.sets.iter().enumerate().find_map(|(index, set)| {
                (set.marker == c)
                    .then(|| set.match_at(rest))
                    .flatten()
                    .map(|(glyph, len)| (index, glyph, len))
            });
            match found {
                Some((index, glyph, len)) => {
                    let code = PLANE_15 + index as u32 * SET_GLYPHS + glyph;
                    out.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                    rest = &rest[len..];
                }
                None => out.push(c),
            }
        }
        Cow::Owned(out)
    }

    /// The glyph of internal character `c`, `None` for any other character or
    /// one no set has.
    #[must_use]
    pub fn locate(&self, c: char) -> Option<InlineGlyph<'_>> {
        if !is_internal(c) {
            return None;
        }
        let index = u32::from(c) - PLANE_15;
        let set_index = (index / SET_GLYPHS) as usize;
        let glyph = index % SET_GLYPHS;
        let set = self.sets.get(set_index)?;
        ((glyph as usize) < set.cells.len()).then_some(InlineGlyph {
            set_index,
            set,
            glyph,
        })
    }
}

/// The sets a font uses, shared by every copy of the font and replaced while
/// it is in use (by the client, when a mod's set changes).
#[derive(Debug, Clone, Default)]
pub struct InlineHandle(Arc<RwLock<Arc<InlineGlyphs>>>);

impl InlineHandle {
    /// The sets now.
    #[must_use]
    pub fn get(&self) -> Arc<InlineGlyphs> {
        Arc::clone(&self.0.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Replaces the sets.
    pub fn set(&self, glyphs: InlineGlyphs) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(glyphs);
    }
}

impl PartialEq for InlineHandle {
    /// Two handles are equal when they share the sets.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emoji() -> InlineGlyphs {
        let image = |side| InlineImage {
            width: side * 4,
            height: side * 2,
            cell: side,
            glyph: side,
        };
        InlineGlyphs::new(vec![InlineSet::new(
            '\u{EEEE}',
            vec![image(32), image(16), image(24)],
            [("😀", 0), ("👋", 1), ("👋🏽", 2), ("8\u{FE0F}\u{20E3}", 5)],
            (8.0, 9.0, [0.0, 0.0]),
        )])
    }

    fn internal(glyph: u32) -> char {
        char::from_u32(PLANE_15 + glyph).unwrap()
    }

    #[test]
    fn a_marked_sequence_becomes_one_character() {
        let glyphs = emoji();
        let out = glyphs.substitute("hi \u{EEEE}👋🏽!");
        assert_eq!(out, format!("hi {}!", internal(2)));
        // The longest sequence wins; U+FE0F is optional and taken along.
        assert_eq!(
            glyphs.substitute("\u{EEEE}👋\u{EEEE}8\u{20E3}\u{EEEE}8\u{FE0F}\u{20E3}"),
            format!("{}{}{}", internal(1), internal(3), internal(3))
        );
    }

    #[test]
    fn unmarked_unknown_and_internal_text() {
        let glyphs = emoji();
        assert!(matches!(glyphs.substitute("plain 😀"), Cow::Borrowed(_)));
        // A marker without a known sequence stays.
        assert_eq!(glyphs.substitute("\u{EEEE}x"), "\u{EEEE}x");
        // Idempotent: internal characters are kept.
        let once = glyphs.substitute("\u{EEEE}😀 \u{F0001}").into_owned();
        assert_eq!(once, format!("{} \u{F0001}", internal(0)));
        assert!(matches!(glyphs.substitute(&once), Cow::Borrowed(_)));
        // Without sets nothing changes.
        assert_eq!(
            InlineGlyphs::default().substitute("a\u{EEEE}😀"),
            "a\u{EEEE}😀"
        );
    }

    #[test]
    fn internal_characters_locate_their_glyph() {
        let glyphs = emoji();
        let found = glyphs.locate(internal(3)).unwrap();
        assert_eq!((found.set_index, found.glyph), (0, 3));
        assert!(glyphs.locate(internal(4)).is_none());
        assert!(glyphs.locate(internal(SET_GLYPHS)).is_none());
        assert!(glyphs.locate('a').is_none());
    }

    #[test]
    fn the_image_is_the_smallest_large_enough() {
        let glyphs = emoji();
        let set = &glyphs.sets()[0];
        assert_eq!(set.pick_image(8.0), 1);
        assert_eq!(set.pick_image(16.0), 1);
        assert_eq!(set.pick_image(18.0), 2);
        assert_eq!(set.pick_image(30.0), 0);
        assert_eq!(set.pick_image(100.0), 0);
    }

    #[test]
    fn uvs_count_cells_row_by_row() {
        let glyphs = emoji();
        let set = &glyphs.sets()[0];
        // Glyph 3 is cell 5: column 1 of row 1 in a 4 × 2 grid.
        assert_eq!(set.uv(1, 3), Some([0.25, 0.5, 0.5, 1.0]));
        assert_eq!(set.uv(0, 0), Some([0.0, 0.0, 0.25, 0.5]));
        assert_eq!(set.uv(3, 0), None);
    }

    #[test]
    fn the_font_measures_wraps_and_shadows_a_glyph() {
        use crate::draw::DrawCommand;
        use crate::styled_text::{draw_styled, StyledRun};
        use crate::{DrawList, FontAtlas};

        let font = FontAtlas::fallback();
        let copy = font.clone();
        font.set_inline_glyphs(emoji());
        let a = font.measure("a", 1.0);
        assert_eq!(copy.measure("a\u{EEEE}😀", 1.0), a + 9.0);
        assert_eq!(font.measure("\u{EEEE}👋🏽\u{EEEE}👋", 2.0), 36.0);
        assert_eq!(font.pen_advance(internal(1)), 9.0);
        assert!(font.glyph_or_fallback(internal(1)).is_none());
        let lines = crate::legacy_text::wrap_legacy(&font, "\u{EEEE}😀 \u{EEEE}😀", 15.0);
        assert_eq!(lines.len(), 2, "{lines:?}");

        let mut list = DrawList::new();
        let runs = [StyledRun::plain("\u{EEEE}😀", [1.0; 4])];
        draw_styled(&mut list, &font, [0.0, 0.0], &runs, 1.0, true, 0);
        let texts: Vec<(String, bool)> = list
            .commands()
            .iter()
            .filter_map(|command| match command {
                DrawCommand::Text { text, style, .. } => Some((text.clone(), style.shadow)),
                _ => None,
            })
            .collect();
        let glyph = internal(0).to_string();
        assert_eq!(texts, [(glyph.clone(), true), (glyph, false)]);
    }

    #[test]
    fn a_handle_is_shared_by_its_clones() {
        let handle = InlineHandle::default();
        let copy = handle.clone();
        handle.set(emoji());
        assert_eq!(copy.get().sets().len(), 1);
        assert_eq!(handle, copy);
        assert_ne!(handle, InlineHandle::default());
    }
}

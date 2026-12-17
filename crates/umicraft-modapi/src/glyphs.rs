// SPDX-License-Identifier: MIT OR Apache-2.0

//! Inline glyphs (API 1.9): colour images drawn in text in place of a marker
//! and a sequence.

use std::mem::size_of;

use umicraft_modapi_sys::{UmiGlyph, UmiGlyphImage, UmiGlyphSet, UmiStatus};

use crate::host::{self, utf8};
use crate::ModError;

/// One atlas of a [`GlyphSet`]: square cells of `cell` pixels counted row by
/// row from the top left, each glyph `glyph` pixels wide in the top left of
/// its cell.
#[derive(Debug, Clone, Copy)]
pub struct GlyphImage<'a> {
    /// `width * height * 4` bytes of straight-alpha RGBA, row by row from the
    /// top.
    pub rgba: &'a [u8],
    /// Width in pixels, 1 to 8192.
    pub width: u32,
    /// Height in pixels, 1 to 8192.
    pub height: u32,
    /// Side of a cell in pixels.
    pub cell: u32,
    /// Side of a glyph in pixels, at most `cell`.
    pub glyph: u32,
}

/// What [`Glyphs::set`] gives the text renderer. Metrics are in text units,
/// the game font's pixels at scale 1 (a line is 9 high).
#[derive(Debug, Clone, Copy)]
pub struct GlyphSet<'a> {
    /// The character that introduces a glyph: U+E000 to U+F8FF or U+100000
    /// to U+10FFFD.
    pub marker: char,
    /// One to four images of the same glyphs at different sizes; the renderer
    /// picks the smallest that is large enough.
    pub images: &'a [GlyphImage<'a>],
    /// Each sequence (1 to 64 bytes) and its cell, the same in every image.
    pub glyphs: &'a [(&'a str, u32)],
    /// Side the glyph is drawn at, `0 < glyph_size <= 64`.
    pub glyph_size: f32,
    /// How far the pen moves past a glyph, `0..=64`.
    pub advance: f32,
    /// Offset of the glyph from the pen position and the top of the line,
    /// each within 16.
    pub offset: [f32; 2],
}

/// The mod's inline glyph set: wherever the game font draws text, the marker
/// followed by one of the set's sequences is drawn as that glyph's image, in
/// its own colours and without a shadow. The set lasts until replaced or the
/// client exits.
///
/// Cheap to copy and usable from any thread, also during `init`. Get one with
/// [`InitCx::glyphs`](crate::InitCx::glyphs).
///
/// ```ignore
/// cx.glyphs().set(&GlyphSet {
///     marker: '\u{EEEE}',
///     images: &[GlyphImage { rgba: &pixels, width: 1024, height: 2048, cell: 16, glyph: 16 }],
///     glyphs: &[("😀", 0), ("👋", 1)],
///     glyph_size: 8.0,
///     advance: 9.0,
///     offset: [0.0, 0.0],
/// })?;
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Glyphs;

impl Glyphs {
    /// Gives `set` to the text renderer, replacing the mod's set before. The
    /// host copies the images and sequences during the call. A later mod in
    /// load order wins a marker.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] with `INVALID_ARGUMENT` for a bad marker,
    /// image, glyph or metric (also an image whose `rgba` is not `width *
    /// height * 4` bytes, refused before the host reads it), with `DENIED`
    /// once the mod has failed.
    pub fn set(&self, set: &GlyphSet<'_>) -> Result<(), ModError> {
        let sized = set.images.iter().all(|image| {
            (image.width as usize)
                .checked_mul(image.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                == Some(image.rgba.len())
        });
        let (Ok(image_count), Ok(glyph_count)) = (
            u32::try_from(set.images.len()),
            u32::try_from(set.glyphs.len()),
        ) else {
            return Err(ModError::HostRefused(UmiStatus::INVALID_ARGUMENT));
        };
        if !sized {
            return Err(ModError::HostRefused(UmiStatus::INVALID_ARGUMENT));
        }
        let images: Vec<UmiGlyphImage> = set
            .images
            .iter()
            .map(|image| UmiGlyphImage {
                rgba: image.rgba.as_ptr(),
                width: image.width,
                height: image.height,
                cell: image.cell,
                glyph: image.glyph,
            })
            .collect();
        let glyphs: Vec<UmiGlyph> = set
            .glyphs
            .iter()
            .map(|&(sequence, cell)| UmiGlyph {
                sequence: utf8(sequence),
                cell,
            })
            .collect();
        let raw = UmiGlyphSet {
            size: size_of::<UmiGlyphSet>() as u32,
            marker: u32::from(set.marker),
            images: images.as_ptr(),
            glyphs: glyphs.as_ptr(),
            image_count,
            glyph_count,
            glyph_size: set.glyph_size,
            advance: set.advance,
            offset: set.offset,
        };
        host::call(|host, me| (host.glyph_set)(me, &raw)).and_then(ModError::check)
    }

    /// Removes the mod's set: its marked text is drawn as plain text again.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] with `DENIED` once the mod has failed.
    pub fn clear(&self) -> Result<(), ModError> {
        host::call(|host, me| (host.glyph_set)(me, std::ptr::null())).and_then(ModError::check)
    }
}

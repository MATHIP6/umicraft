// SPDX-License-Identifier: MIT OR Apache-2.0

//! Inline glyphs (API 1.9, ADR-0112): images drawn in text in place of a marker
//! and a sequence.

use crate::types::UmiStr;

/// One atlas of a glyph set: a grid of square cells counted row by row from
/// the top left, each glyph in the top left of its cell.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UmiGlyphImage {
    /// `width * height * 4` bytes of straight-alpha RGBA, row by row from the
    /// top.
    pub rgba: *const u8,
    /// Width in pixels, 1 to 8192.
    pub width: u32,
    /// Height in pixels, 1 to 8192.
    pub height: u32,
    /// Side of a cell in pixels, at most the width and the height.
    pub cell: u32,
    /// Side of a glyph in pixels, 1 to `cell`.
    pub glyph: u32,
}

/// A sequence and the cell that draws it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UmiGlyph {
    /// 1 to `UMI_GLYPH_MAX_SEQUENCE_BYTES` bytes of UTF-8, without control
    /// characters, the marker or a plane 15 character.
    pub sequence: UmiStr,
    /// The cell, the same in every image of the set.
    pub cell: u32,
}

/// What `glyph_set` takes: a marker, the images and glyphs, and the metrics
/// in text units (the game font's pixels at scale 1).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UmiGlyphSet {
    /// `size_of::<UmiGlyphSet>()`; a later API may grow the struct.
    pub size: u32,
    /// The character that introduces a glyph: U+E000 to U+F8FF or U+100000 to
    /// U+10FFFD.
    pub marker: u32,
    /// `image_count` images of the same glyphs at different sizes.
    pub images: *const UmiGlyphImage,
    /// `glyph_count` glyphs.
    pub glyphs: *const UmiGlyph,
    /// 1 to `UMI_GLYPH_MAX_IMAGES`.
    pub image_count: u32,
    /// 1 to `UMI_GLYPH_MAX_GLYPHS`.
    pub glyph_count: u32,
    /// Side the glyph is drawn at, `0 < glyph_size <= 64`.
    pub glyph_size: f32,
    /// How far the pen moves past a glyph, `0..=64`.
    pub advance: f32,
    /// Offset of the glyph from the pen position and the top of the line,
    /// each within 16.
    pub offset: [f32; 2],
}

/// Most images in one glyph set.
pub const UMI_GLYPH_MAX_IMAGES: u32 = 4;
/// Most glyphs in one glyph set.
pub const UMI_GLYPH_MAX_GLYPHS: u32 = 16_384;
/// Longest sequence, in bytes.
pub const UMI_GLYPH_MAX_SEQUENCE_BYTES: usize = 64;
/// Largest side of a glyph image, in pixels.
pub const UMI_GLYPH_MAX_IMAGE_SIDE: u32 = 8192;
/// Most pixel bytes of all the images of a set together (96 MiB).
pub const UMI_GLYPH_MAX_PIXEL_BYTES: usize = 96 << 20;

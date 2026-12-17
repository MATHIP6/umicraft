// SPDX-License-Identifier: MIT OR Apache-2.0

//! The unsafe edge of `glyph_set` (API 1.9, ADR-0112): the mod's set, images and
//! sequences are copied here; validation and storage are in [`crate::glyphs`].
#![allow(unsafe_code)]

use std::mem::size_of;

use umicraft_modapi_sys::{
    UmiGlyph, UmiGlyphImage, UmiGlyphSet, UmiModHandle, UmiStatus, UMI_GLYPH_MAX_GLYPHS,
    UMI_GLYPH_MAX_IMAGES, UMI_GLYPH_MAX_IMAGE_SIDE, UMI_GLYPH_MAX_PIXEL_BYTES,
    UMI_GLYPH_MAX_SEQUENCE_BYTES,
};

use super::{guarded, utf8_of};
use crate::glyphs::{GlyphImage, GlyphSetParts};

/// Borrows `count` structs from `ptr`, `None` for a null pointer, a count of
/// zero or above `max`.
fn array_of<'a, T>(ptr: *const T, count: u32, max: u32) -> Option<&'a [T]> {
    if ptr.is_null() || count == 0 || count > max {
        return None;
    }
    // SAFETY: the ABI promises `ptr` points to `count` live structs for the
    // duration of the call; null and an unbounded count were excluded above.
    Some(unsafe { core::slice::from_raw_parts(ptr, count as usize) })
}

/// Copies an image's pixels, `None` for a bad size or a null pointer.
fn image_of(raw: &UmiGlyphImage) -> Option<GlyphImage> {
    let side = 1..=UMI_GLYPH_MAX_IMAGE_SIDE;
    if raw.rgba.is_null() || !side.contains(&raw.width) || !side.contains(&raw.height) {
        return None;
    }
    let len = raw.width as usize * raw.height as usize * 4;
    if len > UMI_GLYPH_MAX_PIXEL_BYTES {
        return None;
    }
    // SAFETY: the ABI promises `rgba` points to `width * height * 4` readable
    // bytes for the duration of the call; both sides were bounded above.
    let rgba = unsafe { core::slice::from_raw_parts(raw.rgba, len) };
    Some(GlyphImage {
        width: raw.width,
        height: raw.height,
        cell: raw.cell,
        glyph: raw.glyph,
        rgba: rgba.into(),
    })
}

/// Copies the set, `None` when a pointer, count or string is unreadable.
fn parts_of(set: *const UmiGlyphSet) -> Option<GlyphSetParts> {
    // SAFETY: the set starts with a `u32` size and the ABI promises a non-null
    // pointer to a live struct of the mod's own version; null is checked first.
    let size = (!set.is_null()).then(|| unsafe { set.cast::<u32>().read() })?;
    if (size as usize) < size_of::<UmiGlyphSet>() {
        return None;
    }
    // SAFETY: the mod declared at least `size_of::<UmiGlyphSet>()` readable
    // bytes, every field this host knows.
    let raw = unsafe { set.read() };
    let images = array_of(raw.images, raw.image_count, UMI_GLYPH_MAX_IMAGES)?;
    let glyphs = array_of(raw.glyphs, raw.glyph_count, UMI_GLYPH_MAX_GLYPHS)?;
    let mut pixel_bytes = 0usize;
    let mut copied = Vec::with_capacity(images.len());
    for image in images {
        let image = image_of(image)?;
        pixel_bytes += image.rgba.len();
        if pixel_bytes > UMI_GLYPH_MAX_PIXEL_BYTES {
            return None;
        }
        copied.push(image);
    }
    let glyphs = glyphs
        .iter()
        .map(|glyph: &UmiGlyph| {
            utf8_of(glyph.sequence, UMI_GLYPH_MAX_SEQUENCE_BYTES)
                .map(|sequence| (Box::from(sequence), glyph.cell))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(GlyphSetParts {
        marker: raw.marker,
        images: copied,
        glyphs,
        glyph_size: raw.glyph_size,
        advance: raw.advance,
        offset: raw.offset,
    })
}

pub(super) extern "C" fn host_glyph_set(me: UmiModHandle, set: *const UmiGlyphSet) -> UmiStatus {
    guarded(me, |cx| {
        if set.is_null() {
            return cx.set_glyph_set(None);
        }
        match parts_of(set).and_then(|parts| parts.validate(cx.id().clone())) {
            Some(set) => cx.set_glyph_set(Some(set)),
            None => UmiStatus::INVALID_ARGUMENT,
        }
    })
}

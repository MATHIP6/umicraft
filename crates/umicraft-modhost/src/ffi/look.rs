// SPDX-License-Identifier: MIT OR Apache-2.0

//! The unsafe edge of the `look_*` host functions (API 1.7, ADR-0110): the mod's
//! structs, strings and bytes are read here; validation and storage are in
//! [`crate::looks`].
#![allow(unsafe_code)]

use std::mem::size_of;

use umicraft_modapi_sys::{
    UmiBodyLook, UmiBytes, UmiItemLook, UmiLookTarget, UmiModHandle, UmiStatus, UmiTagLook,
    UMI_TAG_LOOK_SIZE_1_7,
};

use super::{bytes_of, guarded};
use crate::context::ModContext;
use crate::looks::{
    BodyLook, ItemLook, LookPart, LookTarget, TagLook, ITEM_SLOTS, MAX_ITEM_NBT_BYTES,
    MAX_TAG_TEXT_UNITS, TAG_SLOTS,
};

/// Reads the target, `None` for a null pointer or an unknown kind.
fn target_of(target: *const UmiLookTarget) -> Option<LookTarget> {
    if target.is_null() {
        return None;
    }
    // SAFETY: the ABI promises a non-null `target` points to a live
    // `UmiLookTarget` for the duration of the call.
    let raw = unsafe { target.read() };
    LookTarget::from_raw(raw.kind, raw.entity, raw.uuid)
}

/// Reads a look struct that starts with its own `size`: `Ok(None)` for a null
/// pointer (remove the part), `Err(())` when the size is below the 1.7 one.
fn sized<T: Copy>(look: *const T) -> Result<Option<T>, ()> {
    if look.is_null() {
        return Ok(None);
    }
    // SAFETY: every look struct starts with a `u32` size and the ABI promises a
    // non-null pointer to a live struct of the mod's own version.
    let size = unsafe { look.cast::<u32>().read() };
    if (size as usize) < size_of::<T>() {
        return Err(());
    }
    // SAFETY: the mod declared at least `size_of::<T>()` readable bytes, which is
    // every field this host knows; a later API's extra fields are not read.
    Ok(Some(unsafe { look.read() }))
}

/// Reads a tag look: the whole struct from a 1.10 mod, the 1.7 fields from an
/// older one (no frame image, no flags). `Ok(None)` for a null pointer,
/// `Err(())` below the 1.7 size.
fn tag_look_of(look: *const UmiTagLook) -> Result<Option<UmiTagLook>, ()> {
    if look.is_null() {
        return Ok(None);
    }
    // SAFETY: as in `sized`: the struct starts with its `u32` size.
    let size = unsafe { look.cast::<u32>().read() } as usize;
    if size >= size_of::<UmiTagLook>() {
        return sized(look);
    }
    if size < UMI_TAG_LOOK_SIZE_1_7 as usize {
        return Err(());
    }
    // SAFETY: the mod declared the 1.7 size readable; the fields of the 1.7
    // struct end before it, so reading them one by one stays inside.
    let raw = unsafe {
        UmiTagLook {
            size: size as u32,
            frame_color: (&raw const (*look).frame_color).read(),
            text: (&raw const (*look).text).read(),
            normal: (&raw const (*look).normal).read(),
            sneaking: (&raw const (*look).sneaking).read(),
            pointed: (&raw const (*look).pointed).read(),
            frame_image: 0,
            frame_flags: 0,
        }
    };
    Ok(Some(raw))
}

/// Borrows mod-provided NBT, `None` when longer than the limit or a null pointer
/// with a length.
fn nbt_of<'a>(bytes: UmiBytes) -> Option<&'a [u8]> {
    if bytes.len == 0 {
        return Some(&[]);
    }
    if bytes.len > MAX_ITEM_NBT_BYTES || bytes.ptr.is_null() {
        return None;
    }
    // SAFETY: the ABI promises `ptr` points to `len` readable bytes for the
    // duration of the call; null was excluded and `len` is bounded above.
    Some(unsafe { core::slice::from_raw_parts(bytes.ptr, bytes.len) })
}

/// Longest tag text read, in bytes: UTF-8 takes at most 3 bytes per UTF-16 unit.
const MAX_TAG_TEXT_BYTES: usize = MAX_TAG_TEXT_UNITS * 3;

pub(super) extern "C" fn host_look_body(
    me: UmiModHandle,
    target: *const UmiLookTarget,
    look: *const UmiBodyLook,
) -> UmiStatus {
    guarded(me, |cx| {
        let (Some(target), Ok(look)) = (target_of(target), sized(look)) else {
            return UmiStatus::INVALID_ARGUMENT;
        };
        let body = match look {
            None => None,
            Some(raw) => match BodyLook::from_raw(&raw) {
                Some(body) => Some(body),
                None => return UmiStatus::INVALID_ARGUMENT,
            },
        };
        cx.set_look(target, LookPart::Body(body))
    })
}

pub(super) extern "C" fn host_look_tag(
    me: UmiModHandle,
    target: *const UmiLookTarget,
    slot: u32,
    look: *const UmiTagLook,
) -> UmiStatus {
    guarded(me, |cx| {
        let slot = slot as usize;
        let (Some(target), Ok(look), true) =
            (target_of(target), tag_look_of(look), slot < TAG_SLOTS)
        else {
            return UmiStatus::INVALID_ARGUMENT;
        };
        let tag = match look {
            None => None,
            Some(raw) => {
                if raw.text.len > MAX_TAG_TEXT_BYTES {
                    return UmiStatus::INVALID_ARGUMENT;
                }
                let Ok(frame) = cx.tag_frame(raw.frame_image) else {
                    return UmiStatus::INVALID_ARGUMENT;
                };
                match TagLook::from_raw(&raw, bytes_of(raw.text, MAX_TAG_TEXT_BYTES), frame) {
                    Some(tag) => Some(tag),
                    None => return UmiStatus::INVALID_ARGUMENT,
                }
            }
        };
        cx.set_look(target, LookPart::Tag(slot, tag))
    })
}

pub(super) extern "C" fn host_look_item(
    me: UmiModHandle,
    target: *const UmiLookTarget,
    slot: u32,
    look: *const UmiItemLook,
) -> UmiStatus {
    guarded(me, |cx| {
        let slot = slot as usize;
        let (Some(target), Ok(look), true) = (target_of(target), sized(look), slot < ITEM_SLOTS)
        else {
            return UmiStatus::INVALID_ARGUMENT;
        };
        let item = match look {
            None => None,
            Some(raw) => match nbt_of(raw.nbt).and_then(|nbt| ItemLook::from_raw(&raw, nbt)) {
                Some(item) => Some(item),
                None => return UmiStatus::INVALID_ARGUMENT,
            },
        };
        cx.set_look(target, LookPart::Item(slot, item))
    })
}

pub(super) extern "C" fn host_look_clear(me: UmiModHandle) -> UmiStatus {
    guarded(me, ModContext::clear_looks)
}

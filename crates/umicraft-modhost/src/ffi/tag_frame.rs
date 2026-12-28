// SPDX-License-Identifier: MIT OR Apache-2.0

//! The unsafe edge of `tag_frames` (API 1.10, ADR-0113): the mod's frames and
//! pixels are copied here; validation and storage are in [`crate::tag_frames`].
#![allow(unsafe_code)]

use umicraft_modapi_sys::{
    UmiModHandle, UmiStatus, UmiTagFrame, UMI_TAG_FRAMES_MAX, UMI_TAG_FRAME_MAX_SIDE,
};

use super::guarded;
use crate::tag_frames::{TagFrame, TagFrameParts};

/// Copies one frame, `None` for a null pointer, a bad size or a bad value.
fn frame_of(raw: &UmiTagFrame) -> Option<TagFrame> {
    let side = 1..=UMI_TAG_FRAME_MAX_SIDE;
    if raw.rgba.is_null() || !side.contains(&raw.width) || !side.contains(&raw.height) {
        return None;
    }
    let len = raw.width as usize * raw.height as usize * 4;
    // SAFETY: the ABI promises `rgba` points to `width * height * 4` readable
    // bytes for the duration of the call; both sides were bounded above.
    let rgba = unsafe { core::slice::from_raw_parts(raw.rgba, len) };
    TagFrameParts {
        width: raw.width,
        height: raw.height,
        left: raw.left,
        right: raw.right,
        top: raw.top,
        scale: raw.scale,
        anchor: raw.anchor,
        outline: raw.outline,
        outline_opacity: raw.outline_opacity,
        rgba: rgba.into(),
    }
    .validate()
}

pub(super) extern "C" fn host_tag_frames(
    me: UmiModHandle,
    frames: *const UmiTagFrame,
    count: u32,
) -> UmiStatus {
    guarded(me, |cx| {
        if count == 0 {
            return cx.set_tag_frames(Vec::new());
        }
        if frames.is_null() || count > UMI_TAG_FRAMES_MAX {
            return UmiStatus::INVALID_ARGUMENT;
        }
        // SAFETY: the ABI promises `frames` points to `count` live frames for
        // the duration of the call; null and an unbounded count were excluded.
        let raw = unsafe { core::slice::from_raw_parts(frames, count as usize) };
        match raw.iter().map(frame_of).collect::<Option<Vec<_>>>() {
            Some(frames) => cx.set_tag_frames(frames),
            None => UmiStatus::INVALID_ARGUMENT,
        }
    })
}

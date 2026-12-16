// SPDX-License-Identifier: MIT OR Apache-2.0

//! The edge of `screen_button` and `world_env` (API 1.8, ADR-0111); validation
//! and storage are in [`crate::screen`].

use umicraft_modapi_sys::{UmiModHandle, UmiStatus, UmiStr};

use super::{guarded, utf8_of};
use crate::screen::{MAX_SCREEN_KEY_BYTES, MAX_SCREEN_LABEL_UNITS};

/// Longest label read, in bytes: UTF-8 takes at most 3 bytes per UTF-16 unit.
const MAX_SCREEN_LABEL_BYTES: usize = MAX_SCREEN_LABEL_UNITS * 3;

pub(super) extern "C" fn host_screen_button(
    me: UmiModHandle,
    slot: u32,
    key: UmiStr,
    label: UmiStr,
) -> UmiStatus {
    guarded(me, |cx| {
        let (Some(key), Some(label)) = (
            utf8_of(key, MAX_SCREEN_KEY_BYTES),
            utf8_of(label, MAX_SCREEN_LABEL_BYTES),
        ) else {
            return UmiStatus::INVALID_ARGUMENT;
        };
        cx.set_screen_button(slot, key, label)
    })
}

pub(super) extern "C" fn host_world_env(me: UmiModHandle, dimension: i32) -> UmiStatus {
    guarded(me, |cx| cx.set_world_env(dimension))
}

// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tests of the window glue.

use super::redraw::*;
use super::*;
use crate::options::{self};

#[test]
fn a_window_without_the_focus_is_capped_low_and_one_with_it_is_not() {
    assert_eq!(
        frame_cap(options::UNLIMITED_FPS, true),
        options::UNLIMITED_FPS
    );
    assert_eq!(frame_cap(144, true), 144);
    assert_eq!(frame_cap(options::UNLIMITED_FPS, false), BACKGROUND_FPS);
    assert_eq!(frame_cap(20, false), 20, "an option already lower stays");
}

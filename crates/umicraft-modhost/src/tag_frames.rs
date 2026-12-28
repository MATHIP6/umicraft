// SPDX-License-Identifier: MIT OR Apache-2.0

//! Name tag frames (API 1.10, ADR-0113): the frame images a mod gave,
//! validated and copied. A tag look holds the frame it names.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use umicraft_modapi_sys::{UmiStatus, UMI_TAG_FRAMES_MAX, UMI_TAG_FRAME_MAX_SIDE};

use crate::context::ModContext;

/// Largest frame scale, tag units per image pixel.
pub const MAX_TAG_FRAME_SCALE: f32 = 4.0;
/// Largest anchor, in image pixels either way.
pub const MAX_TAG_FRAME_ANCHOR: f32 = 1024.0;
/// Farthest outline from the box, in tag units.
pub const MAX_TAG_FRAME_OUTLINE: f32 = 16.0;

/// Gives every frame its own id, so the renderer can key its texture.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A validated frame image. Equal frames are the same frame (same id).
#[derive(Clone)]
pub struct TagFrame {
    /// Unique for the life of the process; never 0.
    pub id: u64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Width of the left column.
    pub left: u32,
    /// Width of the right column.
    pub right: u32,
    /// Height of the top band.
    pub top: u32,
    /// Tag units per image pixel.
    pub scale: f32,
    /// The columns and rows laid on the box's left, top, right and bottom
    /// edges, in image pixels.
    pub anchor: [f32; 4],
    /// Tag units from the box to the outside of the one-unit outline; 0 for
    /// no outline.
    pub outline: f32,
    /// Opacity of the outline's top and bottom lines.
    pub outline_opacity: [f32; 2],
    /// `width * height * 4` bytes of straight-alpha RGBA.
    pub rgba: Box<[u8]>,
}

impl PartialEq for TagFrame {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl fmt::Debug for TagFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TagFrame")
            .field("id", &self.id)
            .field("size", &(self.width, self.height))
            .field("cut", &(self.left, self.right, self.top))
            .field("scale", &self.scale)
            .field("anchor", &self.anchor)
            .field("outline", &(self.outline, self.outline_opacity))
            .finish_non_exhaustive()
    }
}

/// A frame as a mod gave it, before validation.
#[derive(Debug, Clone, PartialEq)]
pub struct TagFrameParts {
    /// See [`TagFrame::width`].
    pub width: u32,
    /// See [`TagFrame::height`].
    pub height: u32,
    /// See [`TagFrame::left`].
    pub left: u32,
    /// See [`TagFrame::right`].
    pub right: u32,
    /// See [`TagFrame::top`].
    pub top: u32,
    /// See [`TagFrame::scale`].
    pub scale: f32,
    /// See [`TagFrame::anchor`].
    pub anchor: [f32; 4],
    /// See [`TagFrame::outline`].
    pub outline: f32,
    /// See [`TagFrame::outline_opacity`].
    pub outline_opacity: [f32; 2],
    /// See [`TagFrame::rgba`].
    pub rgba: Box<[u8]>,
}

impl TagFrameParts {
    /// The frame, with a fresh id; `None` for a bad size, cut, scale,
    /// anchor or outline.
    #[must_use]
    pub fn validate(self) -> Option<TagFrame> {
        let side = 1..=UMI_TAG_FRAME_MAX_SIDE;
        let ok = side.contains(&self.width)
            && side.contains(&self.height)
            && self.rgba.len() == self.width as usize * self.height as usize * 4
            && u64::from(self.left) + u64::from(self.right) <= u64::from(self.width)
            && self.top <= self.height
            && self.scale > 0.0
            && self.scale <= MAX_TAG_FRAME_SCALE
            && self
                .anchor
                .iter()
                .all(|a| (-MAX_TAG_FRAME_ANCHOR..=MAX_TAG_FRAME_ANCHOR).contains(a))
            && (self.outline == 0.0 || (1.0..=MAX_TAG_FRAME_OUTLINE).contains(&self.outline))
            && self
                .outline_opacity
                .iter()
                .all(|opacity| (0.0..=1.0).contains(opacity));
        ok.then(|| TagFrame {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            width: self.width,
            height: self.height,
            left: self.left,
            right: self.right,
            top: self.top,
            scale: self.scale,
            anchor: self.anchor,
            outline: self.outline,
            outline_opacity: self.outline_opacity,
            rgba: self.rgba,
        })
    }
}

/// The frames one mod gave.
#[derive(Debug, Default)]
pub(crate) struct ModTagFrames(Mutex<Vec<Arc<TagFrame>>>);

impl ModTagFrames {
    fn lock(&self) -> MutexGuard<'_, Vec<Arc<TagFrame>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The mod's frame `index`.
    pub(crate) fn get(&self, index: usize) -> Option<Arc<TagFrame>> {
        self.lock().get(index).cloned()
    }
}

impl ModContext {
    /// Replaces the mod's frames; an empty list removes them. Looks already
    /// set keep the frame they hold.
    ///
    /// `DENIED` once the mod has failed, `INVALID_ARGUMENT` past
    /// [`UMI_TAG_FRAMES_MAX`]; callable during `init` and from any thread.
    pub fn set_tag_frames(&self, frames: Vec<TagFrame>) -> UmiStatus {
        if self.is_failed() {
            return UmiStatus::DENIED;
        }
        if frames.len() > UMI_TAG_FRAMES_MAX as usize {
            return UmiStatus::INVALID_ARGUMENT;
        }
        *self.tag_frames.lock() = frames.into_iter().map(Arc::new).collect();
        UmiStatus::OK
    }

    /// The frame a tag look's `frame_image` names: `Ok(None)` for 0,
    /// `Err` for a frame the mod does not have.
    pub(crate) fn tag_frame(&self, frame_image: u32) -> Result<Option<Arc<TagFrame>>, ()> {
        match frame_image {
            0 => Ok(None),
            n => self.tag_frames.get(n as usize - 1).map(Some).ok_or(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn parts() -> TagFrameParts {
        TagFrameParts {
            width: 64,
            height: 32,
            left: 8,
            right: 8,
            top: 16,
            scale: 0.5,
            anchor: [2.0, 9.0, 62.0, 23.0],
            outline: 3.0,
            outline_opacity: [1.0, 0.25],
            rgba: vec![0; 64 * 32 * 4].into(),
        }
    }

    #[test]
    fn a_frame_gets_a_fresh_id_and_frames_equal_by_id() {
        let a = parts().validate().unwrap();
        let b = parts().validate().unwrap();
        assert_ne!(a.id, 0);
        assert_ne!(a, b);
        assert_eq!(a, a.clone());
    }

    #[test]
    fn bad_sizes_cuts_scales_anchors_and_outlines_are_refused() {
        let bad: [fn(&mut TagFrameParts); 12] = [
            |p| p.width = 0,
            |p| p.height = 513,
            |p| p.rgba = vec![0; 4].into(),
            |p| p.right = 57,
            |p| p.top = 33,
            |p| p.scale = 0.0,
            |p| p.scale = 4.5,
            |p| p.anchor[3] = f32::NAN,
            |p| p.outline = 0.5,
            |p| p.outline = 17.0,
            |p| p.outline = f32::NAN,
            |p| p.outline_opacity[1] = 1.5,
        ];
        for (n, change) in bad.iter().enumerate() {
            let mut p = parts();
            change(&mut p);
            assert!(p.validate().is_none(), "case {n}");
        }
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0

//! Entity looks (API 1.7, ADR-0110): how the client draws an entity, set by a
//! mod and kept until changed. Only what is drawn changes; the hitbox, the
//! physics and what the server reads stay vanilla.

use crate::{UmiBytes, UmiStr};

/// [`UmiLookTarget::kind`]: `entity` is the server's entity id.
pub const UMI_LOOK_TARGET_ENTITY: u32 = 0;
/// [`UmiLookTarget::kind`]: `uuid` is a player's UUID, matched to the entity
/// when it is drawn.
pub const UMI_LOOK_TARGET_PLAYER: u32 = 1;

/// The entity a look applies to.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UmiLookTarget {
    /// `UMI_LOOK_TARGET_*`.
    pub kind: u32,
    /// The server's entity id, for `UMI_LOOK_TARGET_ENTITY`.
    pub entity: i32,
    /// The player's UUID, big-endian as on the wire, for `UMI_LOOK_TARGET_PLAYER`.
    pub uuid: [u8; 16],
}

/// [`UmiBodyLook::flags`]: `scale` applies.
pub const UMI_LOOK_SCALE: u32 = 1;
/// [`UmiBodyLook::flags`]: `opacity` applies.
pub const UMI_LOOK_OPACITY: u32 = 2;
/// [`UmiBodyLook::flags`]: `model` and `model_offset` apply.
pub const UMI_LOOK_MODEL: u32 = 4;
/// [`UmiBodyLook::model`]: the player model.
pub const UMI_LOOK_MODEL_PLAYER: i32 = -1;

/// The size, opacity and model an entity is drawn with.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UmiBodyLook {
    /// `size_of::<UmiBodyLook>()`; a later API may grow the struct.
    pub size: u32,
    /// `UMI_LOOK_*`: which of the fields below apply.
    pub flags: u32,
    /// Width, height and depth factors, each in `0.01..=16`, about the feet.
    pub scale: [f32; 3],
    /// `0..=1`; below 1 the model is translucent, at 0 it is not drawn.
    pub opacity: f32,
    /// A 1.8 mob type id (as in `Spawn Mob`) or `UMI_LOOK_MODEL_PLAYER`.
    pub model: i32,
    /// Added to the model's position, in blocks, each within 16.
    pub model_offset: [f32; 3],
}

/// `look_tag` slot: the entity's own name tag.
pub const UMI_TAG_MAIN: u32 = 0;
/// `look_tag` slot: a line above the name tag.
pub const UMI_TAG_ABOVE: u32 = 1;
/// `look_tag` slot: a line below the name tag.
pub const UMI_TAG_BELOW: u32 = 2;
/// [`UmiTagState::teams`]: shown to everyone.
pub const UMI_TAG_TEAMS_ALWAYS: u32 = 0;
/// [`UmiTagState::teams`]: hidden from every player in a team.
pub const UMI_TAG_TEAMS_NEVER: u32 = 1;
/// [`UmiTagState::teams`]: hidden from the players of other teams.
pub const UMI_TAG_TEAMS_HIDE_OTHER: u32 = 2;
/// [`UmiTagState::teams`]: hidden from the players of the entity's team.
pub const UMI_TAG_TEAMS_HIDE_OWN: u32 = 3;

/// How a tag is drawn in one state of the entity.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UmiTagState {
    /// Farthest distance it is drawn at, in blocks, at most 256; negative
    /// keeps the vanilla one.
    pub distance: f32,
    /// Text opacity in `0..=1`; negative keeps the vanilla one.
    pub opacity: f32,
    /// Text opacity behind blocks in `0..=1`; negative keeps the vanilla one.
    pub wall_opacity: f32,
    /// Size factor, at most 16; zero or negative keeps the vanilla one.
    pub scale: f32,
    /// `UMI_TAG_TEAMS_*`.
    pub teams: u32,
}

/// A name tag or a line above or below it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UmiTagLook {
    /// `size_of::<UmiTagLook>()`; a later API may grow the struct.
    pub size: u32,
    /// `0xAARRGGBB` of a one-pixel frame; alpha 0 draws none.
    pub frame_color: u32,
    /// Legacy `§` text, at most 256 UTF-16 units. Empty on the main slot keeps
    /// the entity's name; an empty extra line is not drawn.
    pub text: UmiStr,
    /// While the entity stands.
    pub normal: UmiTagState,
    /// While the entity sneaks.
    pub sneaking: UmiTagState,
    /// While the local player points at the entity.
    pub pointed: UmiTagState,
    /// 0 for none, `n` for the mod's frame `n - 1` given by `tag_frames`,
    /// drawn instead of the one-pixel frame and tinted by `frame_color`.
    /// Read only from a struct whose `size` covers it. Added in API 1.10.
    pub frame_image: u32,
    /// `UMI_TAG_FRAME_*` bits. Added in API 1.10.
    pub frame_flags: u32,
}

/// `size` of a 1.7 to 1.9 [`UmiTagLook`], without `frame_image` and
/// `frame_flags`; the host still takes it.
pub const UMI_TAG_LOOK_SIZE_1_7: u32 = 88;

/// `frame_flags`: the tint cycles through the hues instead of using
/// `frame_color`'s RGB.
pub const UMI_TAG_FRAME_CHROMATIC: u32 = 1;

/// Most frames a mod gives `tag_frames`.
pub const UMI_TAG_FRAMES_MAX: u32 = 8;

/// Largest side of a frame image, in pixels.
pub const UMI_TAG_FRAME_MAX_SIDE: u32 = 512;

/// A frame drawn around name tags (API 1.10, ADR-0113): an image cut into a
/// left and a right column and the centre between them, a top band and the
/// bottom below it. The left pieces follow the left edge of the tag's box,
/// the right pieces its right edge, the centre pieces stay centred; the top
/// pieces follow the top edge and the bottom ones the bottom edge.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UmiTagFrame {
    /// `width * height * 4` bytes of straight-alpha RGBA, row by row from the
    /// top, read during the call.
    pub rgba: *const u8,
    /// Width in pixels, 1 to 512.
    pub width: u32,
    /// Height in pixels, 1 to 512.
    pub height: u32,
    /// Width of the left column.
    pub left: u32,
    /// Width of the right column; `left + right <= width`.
    pub right: u32,
    /// Height of the top band, at most `height`; the bottom band is the rest.
    pub top: u32,
    /// Tag units (the font's pixels at the tag's scale) per image pixel, in
    /// `(0, 4]`.
    pub scale: f32,
    /// In image pixels, each finite and within 1024: the column laid on the
    /// box's left edge, the row laid on its top edge, the column laid on its
    /// right edge, the row laid on its bottom edge.
    pub anchor: [f32; 4],
    /// 0 for no outline, else the tag units, 1 to 16, from the box to the
    /// outside of a rectangle of one-unit lines drawn under the image and
    /// stretched with the tag; the tag's background then reaches the lines.
    pub outline: f32,
    /// Opacity of the outline's top and bottom lines, each `0..=1`, times the
    /// tint's; the sides fade from one to the other.
    pub outline_opacity: [f32; 2],
}

/// `look_item` slot: the held item.
pub const UMI_LOOK_SLOT_HELD: u32 = 0;
/// `look_item` slot: boots.
pub const UMI_LOOK_SLOT_FEET: u32 = 1;
/// `look_item` slot: leggings.
pub const UMI_LOOK_SLOT_LEGS: u32 = 2;
/// `look_item` slot: chestplate.
pub const UMI_LOOK_SLOT_CHEST: u32 = 3;
/// `look_item` slot: helmet or head.
pub const UMI_LOOK_SLOT_HEAD: u32 = 4;

/// The item an entity is drawn with in one slot.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UmiItemLook {
    /// `size_of::<UmiItemLook>()`; a later API may grow the struct.
    pub size: u32,
    /// Item id; `-1` draws the slot empty.
    pub item: i16,
    /// Item damage (metadata).
    pub damage: i16,
    /// Raw NBT compound as on the wire, at most 32 KiB; empty for none.
    pub nbt: UmiBytes,
}

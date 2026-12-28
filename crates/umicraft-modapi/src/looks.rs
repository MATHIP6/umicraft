// SPDX-License-Identifier: MIT OR Apache-2.0

//! Entity looks (API 1.7): how the client draws an entity, kept until changed.

use std::mem::size_of;

use umicraft_modapi_sys::{
    UmiBodyLook, UmiBytes, UmiItemLook, UmiLookTarget, UmiStatus, UmiStr, UmiTagFrame, UmiTagLook,
    UmiTagState, UMI_LOOK_MODEL, UMI_LOOK_MODEL_PLAYER, UMI_LOOK_OPACITY, UMI_LOOK_SCALE,
    UMI_LOOK_SLOT_CHEST, UMI_LOOK_SLOT_FEET, UMI_LOOK_SLOT_HEAD, UMI_LOOK_SLOT_HELD,
    UMI_LOOK_SLOT_LEGS, UMI_LOOK_TARGET_ENTITY, UMI_LOOK_TARGET_PLAYER, UMI_TAG_ABOVE,
    UMI_TAG_BELOW, UMI_TAG_FRAME_CHROMATIC, UMI_TAG_MAIN, UMI_TAG_TEAMS_ALWAYS,
    UMI_TAG_TEAMS_HIDE_OTHER, UMI_TAG_TEAMS_HIDE_OWN, UMI_TAG_TEAMS_NEVER,
};

use crate::{host, ModError};

/// The entity a look applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// The server's entity id.
    Entity(i32),
    /// A player's UUID, big-endian as on the wire; matched to the player's
    /// entity when it is drawn, even if it spawns later.
    Player([u8; 16]),
}

impl Target {
    fn raw(self) -> UmiLookTarget {
        match self {
            Self::Entity(entity) => UmiLookTarget {
                kind: UMI_LOOK_TARGET_ENTITY,
                entity,
                uuid: [0; 16],
            },
            Self::Player(uuid) => UmiLookTarget {
                kind: UMI_LOOK_TARGET_PLAYER,
                entity: 0,
                uuid,
            },
        }
    }
}

/// The model an entity is drawn as.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Model {
    /// A 1.8 mob type id (as in `Spawn Mob`: 90 pig, 54 zombie...) or
    /// [`Model::PLAYER`]. An id the client cannot draw keeps the entity's model.
    pub kind: i32,
    /// Added to the model's position, in blocks, each within 16.
    pub offset: [f32; 3],
}

impl Model {
    /// The player model.
    pub const PLAYER: i32 = UMI_LOOK_MODEL_PLAYER;
}

/// The size, opacity and model an entity is drawn with; `None` keeps the
/// entity's own.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BodyLook {
    /// Width, height and depth factors, each in `0.01..=16`, about the feet.
    pub scale: Option<[f32; 3]>,
    /// `0..=1`; below 1 the model is translucent, at 0 it is not drawn.
    pub opacity: Option<f32>,
    /// Another model.
    pub model: Option<Model>,
}

impl BodyLook {
    fn raw(&self) -> UmiBodyLook {
        let flag = |present: bool, flag: u32| if present { flag } else { 0 };
        let model = self.model.unwrap_or(Model {
            kind: 0,
            offset: [0.0; 3],
        });
        UmiBodyLook {
            size: size_of::<UmiBodyLook>() as u32,
            flags: flag(self.scale.is_some(), UMI_LOOK_SCALE)
                | flag(self.opacity.is_some(), UMI_LOOK_OPACITY)
                | flag(self.model.is_some(), UMI_LOOK_MODEL),
            scale: self.scale.unwrap_or([1.0; 3]),
            opacity: self.opacity.unwrap_or(1.0),
            model: model.kind,
            model_offset: model.offset,
        }
    }
}

/// Where a tag goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TagSlot {
    /// The entity's own name tag.
    Main,
    /// A line above it.
    Above,
    /// A line below it.
    Below,
}

/// Which players see a tag, by scoreboard team.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TagTeams {
    /// Everyone.
    #[default]
    Always,
    /// No player in a team.
    Never,
    /// Not the players of other teams.
    HideOther,
    /// Not the players of the entity's team.
    HideOwn,
}

/// How a tag is drawn in one state of the entity; `None` keeps the vanilla
/// value.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TagState {
    /// Farthest distance it is drawn at, in blocks, at most 256.
    pub distance: Option<f32>,
    /// Text opacity, `0..=1`.
    pub opacity: Option<f32>,
    /// Text opacity behind blocks, `0..=1`.
    pub wall_opacity: Option<f32>,
    /// Size factor, at most 16.
    pub scale: Option<f32>,
    /// Team rule.
    pub teams: TagTeams,
}

impl TagState {
    fn raw(&self) -> UmiTagState {
        UmiTagState {
            distance: self.distance.unwrap_or(-1.0),
            opacity: self.opacity.unwrap_or(-1.0),
            wall_opacity: self.wall_opacity.unwrap_or(-1.0),
            scale: self.scale.unwrap_or(0.0),
            teams: match self.teams {
                TagTeams::Always => UMI_TAG_TEAMS_ALWAYS,
                TagTeams::Never => UMI_TAG_TEAMS_NEVER,
                TagTeams::HideOther => UMI_TAG_TEAMS_HIDE_OTHER,
                TagTeams::HideOwn => UMI_TAG_TEAMS_HIDE_OWN,
            },
        }
    }
}

/// A name tag or a line above or below it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TagLook<'a> {
    /// Legacy `§` text, at most 256 UTF-16 units. Empty on the main tag keeps
    /// the entity's name; an empty extra line is not drawn.
    pub text: &'a str,
    /// `0xAARRGGBB` of a one-pixel frame around the tag, or the tint of
    /// `frame_image`.
    pub frame: Option<u32>,
    /// One of the mod's [`Looks::tag_frames`], by index, drawn around the tag
    /// instead of the one-pixel frame and tinted by `frame` (white without
    /// it). API 1.10.
    pub frame_image: Option<u8>,
    /// Cycles the frame image's tint through the hues, keeping `frame`'s
    /// alpha. API 1.10.
    pub chromatic: bool,
    /// While the entity stands.
    pub normal: TagState,
    /// While the entity sneaks.
    pub sneaking: TagState,
    /// While the local player points at the entity.
    pub pointed: TagState,
}

/// A frame image drawn around name tags (API 1.10), cut into six pieces: a
/// `left` and a `right` column and the centre between them, a `top` band and
/// the bottom below it. The left pieces follow the left edge of the tag's box,
/// the right pieces its right edge and the centre pieces stay centred; the top
/// pieces follow the top edge and the bottom ones the bottom edge. Nothing is
/// stretched.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TagFrame<'a> {
    /// `width * height * 4` bytes of straight-alpha RGBA, row by row from the
    /// top.
    pub rgba: &'a [u8],
    /// Width in pixels, 1 to 512.
    pub width: u32,
    /// Height in pixels, 1 to 512.
    pub height: u32,
    /// Width of the left column.
    pub left: u32,
    /// Width of the right column; `left + right <= width`.
    pub right: u32,
    /// Height of the top band, at most `height`.
    pub top: u32,
    /// Tag units (the font's pixels at the tag's scale) per image pixel, in
    /// `(0, 4]`.
    pub scale: f32,
    /// In image pixels, each within 1024: the column laid on the box's left
    /// edge, the row laid on its top edge, the column laid on its right edge
    /// and the row laid on its bottom edge.
    pub anchor: [f32; 4],
    /// One-unit lines around the tag, under the image.
    pub outline: Option<TagOutline>,
}

/// A rectangle of one-unit lines around a framed tag, in the frame's tint. It
/// stretches with the tag, and the tag's background reaches it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TagOutline {
    /// Tag units from the box to the outside of the lines, 1 to 16.
    pub outset: f32,
    /// Opacity of the top line, `0..=1`; the sides fade to the bottom one's.
    pub top: f32,
    /// Opacity of the bottom line, `0..=1`.
    pub bottom: f32,
}

/// The slot of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemSlot {
    /// The held item.
    Held,
    /// Boots.
    Feet,
    /// Leggings.
    Legs,
    /// Chestplate.
    Chest,
    /// Helmet or head.
    Head,
}

impl ItemSlot {
    fn raw(self) -> u32 {
        match self {
            Self::Held => UMI_LOOK_SLOT_HELD,
            Self::Feet => UMI_LOOK_SLOT_FEET,
            Self::Legs => UMI_LOOK_SLOT_LEGS,
            Self::Chest => UMI_LOOK_SLOT_CHEST,
            Self::Head => UMI_LOOK_SLOT_HEAD,
        }
    }
}

/// The item an entity is drawn with in one slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemLook<'a> {
    /// Nothing is drawn in the slot.
    Empty,
    /// This item is drawn instead of the real one.
    Item {
        /// Item id.
        id: i16,
        /// Damage (metadata).
        damage: i16,
        /// Raw NBT compound as on the wire (colours, glint), at most 32 KiB;
        /// empty for none.
        nbt: &'a [u8],
    },
}

/// Changes how entities are drawn: size, opacity, model, name tags and items.
/// Only what is drawn changes; the hitbox and what the server reads stay.
///
/// Cheap to copy and usable from any thread. Get one with
/// [`InitCx::looks`](crate::InitCx::looks). Every call needs
/// `appearance = true` in `mod.toml`; the looks last until changed, cleared or
/// the end of the connection.
///
/// ```ignore
/// let looks = cx.looks();
/// looks.body(Target::Entity(42), Some(&BodyLook { scale: Some([2.0; 3]), ..BodyLook::default() }))?;
/// ```
///
/// # Errors
/// Every method returns [`ModError::HostRefused`] with `DENIED` without the
/// permission or while the mod is disabled, with `INVALID_ARGUMENT` for a value
/// out of range (nothing changes), and [`ModError::Busy`] past 4096 targets.
#[derive(Debug, Clone, Copy)]
pub struct Looks;

impl Looks {
    /// Sets the size, opacity and model of `target`; `None` removes them.
    ///
    /// # Errors
    /// See [`Looks`].
    pub fn body(&self, target: Target, look: Option<&BodyLook>) -> Result<(), ModError> {
        let target = target.raw();
        let raw = look.map(BodyLook::raw);
        let look = raw.as_ref().map_or(core::ptr::null(), core::ptr::from_ref);
        host::call(|host, me| (host.look_body)(me, &target, look)).and_then(ModError::check)
    }

    /// Gives the tag renderer the mod's frame images (API 1.10), replacing the
    /// ones before; an empty slice removes them. A [`TagLook`] names one by
    /// its index here; a look already set keeps the frame it named. Needs no
    /// permission and works during `init`.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] with `INVALID_ARGUMENT` for more than 8
    /// frames or a bad one (also one whose `rgba` is not `width * height * 4`
    /// bytes, refused before the host reads it), with `DENIED` once the mod
    /// has failed.
    pub fn tag_frames(&self, frames: &[TagFrame<'_>]) -> Result<(), ModError> {
        let sized = frames.iter().all(|frame| {
            (frame.width as usize)
                .checked_mul(frame.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                == Some(frame.rgba.len())
        });
        let Ok(count) = u32::try_from(frames.len()) else {
            return Err(ModError::HostRefused(UmiStatus::INVALID_ARGUMENT));
        };
        if !sized {
            return Err(ModError::HostRefused(UmiStatus::INVALID_ARGUMENT));
        }
        let raw: Vec<UmiTagFrame> = frames
            .iter()
            .map(|frame| UmiTagFrame {
                rgba: frame.rgba.as_ptr(),
                width: frame.width,
                height: frame.height,
                left: frame.left,
                right: frame.right,
                top: frame.top,
                scale: frame.scale,
                anchor: frame.anchor,
                outline: frame.outline.map_or(0.0, |outline| outline.outset),
                outline_opacity: frame
                    .outline
                    .map_or([0.0; 2], |outline| [outline.top, outline.bottom]),
            })
            .collect();
        let frames = if raw.is_empty() {
            core::ptr::null()
        } else {
            raw.as_ptr()
        };
        host::call(|host, me| (host.tag_frames)(me, frames, count)).and_then(ModError::check)
    }

    /// Sets a tag of `target`; `None` removes it.
    ///
    /// # Errors
    /// See [`Looks`].
    pub fn tag(
        &self,
        target: Target,
        slot: TagSlot,
        look: Option<&TagLook<'_>>,
    ) -> Result<(), ModError> {
        let target = target.raw();
        let slot = match slot {
            TagSlot::Main => UMI_TAG_MAIN,
            TagSlot::Above => UMI_TAG_ABOVE,
            TagSlot::Below => UMI_TAG_BELOW,
        };
        let raw = look.map(|look| UmiTagLook {
            size: size_of::<UmiTagLook>() as u32,
            frame_color: match (look.frame, look.frame_image) {
                (Some(color), _) => color,
                (None, Some(_)) => 0xFFFF_FFFF,
                (None, None) => 0,
            },
            text: str_view(look.text),
            normal: look.normal.raw(),
            sneaking: look.sneaking.raw(),
            pointed: look.pointed.raw(),
            frame_image: look.frame_image.map_or(0, |index| u32::from(index) + 1),
            frame_flags: if look.chromatic {
                UMI_TAG_FRAME_CHROMATIC
            } else {
                0
            },
        });
        let look = raw.as_ref().map_or(core::ptr::null(), core::ptr::from_ref);
        host::call(|host, me| (host.look_tag)(me, &target, slot, look)).and_then(ModError::check)
    }

    /// Sets the item drawn in `slot` of `target`; `None` removes the change.
    ///
    /// # Errors
    /// See [`Looks`].
    pub fn item(
        &self,
        target: Target,
        slot: ItemSlot,
        look: Option<&ItemLook<'_>>,
    ) -> Result<(), ModError> {
        let target = target.raw();
        let raw = look.map(|look| {
            let (item, damage, nbt) = match *look {
                ItemLook::Empty => (-1, 0, &[][..]),
                ItemLook::Item { id, damage, nbt } => (id, damage, nbt),
            };
            UmiItemLook {
                size: size_of::<UmiItemLook>() as u32,
                item,
                damage,
                nbt: if nbt.is_empty() {
                    UmiBytes::EMPTY
                } else {
                    UmiBytes {
                        ptr: nbt.as_ptr(),
                        len: nbt.len(),
                    }
                },
            }
        });
        let look = raw.as_ref().map_or(core::ptr::null(), core::ptr::from_ref);
        host::call(|host, me| (host.look_item)(me, &target, slot.raw(), look))
            .and_then(ModError::check)
    }

    /// Forgets every look of this mod.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] with `DENIED` without the permission.
    pub fn clear(&self) -> Result<(), ModError> {
        host::call(|host, me| (host.look_clear)(me)).and_then(ModError::check)
    }
}

/// A view of `text` for one host call; null for the empty string.
fn str_view(text: &str) -> UmiStr {
    if text.is_empty() {
        UmiStr::EMPTY
    } else {
        UmiStr {
            ptr: text.as_ptr(),
            len: text.len(),
        }
    }
}

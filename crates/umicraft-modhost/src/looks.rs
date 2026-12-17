// SPDX-License-Identifier: MIT OR Apache-2.0

//! Entity looks (API 1.7, ADR-0110): how a mod wants an entity drawn, kept until
//! it changes them.
//!
//! The `look_*` host functions validate a mod's structs into the types here and
//! store them in the mod's context ([`ModLooks`]); any change bumps a generation
//! the host shares. Once per frame the client asks
//! [`ModHost::looks`](crate::ModHost::looks) for the [`LookTable`] of the enabled
//! mods, merged in load order, which is only rebuilt when a look changed or a mod
//! was switched.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use umicraft_modapi_sys::{
    UmiBodyLook, UmiItemLook, UmiStatus, UmiTagLook, UmiTagState, UMI_LOOK_MODEL,
    UMI_LOOK_MODEL_PLAYER, UMI_LOOK_OPACITY, UMI_LOOK_SCALE, UMI_LOOK_TARGET_ENTITY,
    UMI_LOOK_TARGET_PLAYER, UMI_TAG_FRAME_CHROMATIC, UMI_TAG_TEAMS_ALWAYS,
    UMI_TAG_TEAMS_HIDE_OTHER, UMI_TAG_TEAMS_HIDE_OWN, UMI_TAG_TEAMS_NEVER,
};

use crate::context::ModContext;
use crate::screen::ScreenTable;
use crate::tag_frames::TagFrame;

/// Targets one mod may give looks to.
pub const MAX_LOOK_TARGETS: usize = 4096;
/// Longest tag text, in UTF-16 units.
pub const MAX_TAG_TEXT_UNITS: usize = 256;
/// Largest item NBT, in bytes.
pub const MAX_ITEM_NBT_BYTES: usize = 32 * 1024;
/// Range of a scale factor.
const SCALE_RANGE: (f32, f32) = (0.01, 16.0);
/// Largest model offset on each axis, in blocks.
const MAX_MODEL_OFFSET: f32 = 16.0;
/// Farthest tag distance, in blocks.
const MAX_TAG_DISTANCE: f32 = 256.0;
/// Largest tag scale.
const MAX_TAG_SCALE: f32 = 16.0;
/// Largest model id: the 1.8 mob type ids fit in a byte.
const MAX_MODEL_ID: i32 = 255;

/// The entity a look applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LookTarget {
    /// The server's entity id.
    Entity(i32),
    /// A player's UUID, big-endian.
    Player([u8; 16]),
}

impl LookTarget {
    /// The target of a mod's `UmiLookTarget` fields, `None` for an unknown kind.
    #[must_use]
    pub fn from_raw(kind: u32, entity: i32, uuid: [u8; 16]) -> Option<Self> {
        match kind {
            UMI_LOOK_TARGET_ENTITY => Some(Self::Entity(entity)),
            UMI_LOOK_TARGET_PLAYER => Some(Self::Player(uuid)),
            _ => None,
        }
    }
}

/// The model an entity is drawn as.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelLook {
    /// A 1.8 mob type id, or [`UMI_LOOK_MODEL_PLAYER`].
    pub kind: i32,
    /// Added to the position, in blocks.
    pub offset: [f32; 3],
}

/// Size, opacity and model.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BodyLook {
    /// Width, height and depth factors about the feet.
    pub scale: Option<[f32; 3]>,
    /// `0..=1`.
    pub opacity: Option<f32>,
    /// Another model.
    pub model: Option<ModelLook>,
}

impl BodyLook {
    /// Validates a mod's struct; `None` for a value out of range.
    #[must_use]
    pub fn from_raw(raw: &UmiBodyLook) -> Option<Self> {
        let mut look = Self::default();
        if raw.flags & UMI_LOOK_SCALE != 0 {
            let in_range = |v: f32| (SCALE_RANGE.0..=SCALE_RANGE.1).contains(&v);
            if !raw.scale.iter().all(|&v| in_range(v)) {
                return None;
            }
            look.scale = Some(raw.scale);
        }
        if raw.flags & UMI_LOOK_OPACITY != 0 {
            if !(0.0..=1.0).contains(&raw.opacity) {
                return None;
            }
            look.opacity = Some(raw.opacity);
        }
        if raw.flags & UMI_LOOK_MODEL != 0 {
            let offset_ok = raw
                .model_offset
                .iter()
                .all(|v| v.is_finite() && v.abs() <= MAX_MODEL_OFFSET);
            if !(UMI_LOOK_MODEL_PLAYER..=MAX_MODEL_ID).contains(&raw.model) || !offset_ok {
                return None;
            }
            look.model = Some(ModelLook {
                kind: raw.model,
                offset: raw.model_offset,
            });
        }
        Some(look)
    }
}

/// Which players see a tag, by scoreboard team.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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

/// How a tag is drawn in one state; `None` keeps the vanilla value.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TagState {
    /// Farthest distance, in blocks.
    pub distance: Option<f32>,
    /// Text opacity.
    pub opacity: Option<f32>,
    /// Text opacity behind blocks.
    pub wall_opacity: Option<f32>,
    /// Size factor.
    pub scale: Option<f32>,
    /// Team rule.
    pub teams: TagTeams,
}

impl TagState {
    fn from_raw(raw: &UmiTagState) -> Option<Self> {
        // Negative (or, for the scale, zero) keeps the vanilla value; NaN is a bug.
        let optional = |v: f32, max: f32, zero_is_default: bool| -> Result<Option<f32>, ()> {
            if v.is_nan() || v > max {
                Err(())
            } else if v < 0.0 || (zero_is_default && v == 0.0) {
                Ok(None)
            } else {
                Ok(Some(v))
            }
        };
        Some(Self {
            distance: optional(raw.distance, MAX_TAG_DISTANCE, false).ok()?,
            opacity: optional(raw.opacity, 1.0, false).ok()?,
            wall_opacity: optional(raw.wall_opacity, 1.0, false).ok()?,
            scale: optional(raw.scale, MAX_TAG_SCALE, true).ok()?,
            teams: match raw.teams {
                UMI_TAG_TEAMS_ALWAYS => TagTeams::Always,
                UMI_TAG_TEAMS_NEVER => TagTeams::Never,
                UMI_TAG_TEAMS_HIDE_OTHER => TagTeams::HideOther,
                UMI_TAG_TEAMS_HIDE_OWN => TagTeams::HideOwn,
                _ => return None,
            },
        })
    }
}

/// A name tag or an extra line.
#[derive(Debug, Clone, PartialEq)]
pub struct TagLook {
    /// Legacy `§` text; empty on the main tag keeps the entity's name.
    pub text: Arc<str>,
    /// Straight-alpha RGBA of the frame: a one-pixel frame without
    /// `frame_image`, the image's tint with it.
    pub frame: Option<[f32; 4]>,
    /// The mod's frame image drawn around the tag (API 1.10), as it was when
    /// the look was set.
    pub frame_image: Option<Arc<TagFrame>>,
    /// Whether the frame's tint cycles through the hues (API 1.10).
    pub chromatic: bool,
    /// While the entity stands.
    pub normal: TagState,
    /// While it sneaks.
    pub sneaking: TagState,
    /// While the local player points at it.
    pub pointed: TagState,
}

impl TagLook {
    /// Validates a mod's struct with its text already read and its
    /// `frame_image` already resolved to `frame_image`; `None` for invalid
    /// UTF-8, a text over [`MAX_TAG_TEXT_UNITS`], a value out of range or an
    /// unknown frame flag.
    #[must_use]
    pub fn from_raw(
        raw: &UmiTagLook,
        text: &[u8],
        frame_image: Option<Arc<TagFrame>>,
    ) -> Option<Self> {
        if raw.frame_flags & !UMI_TAG_FRAME_CHROMATIC != 0 {
            return None;
        }
        let text = std::str::from_utf8(text).ok()?;
        if text.encode_utf16().count() > MAX_TAG_TEXT_UNITS {
            return None;
        }
        let alpha = raw.frame_color >> 24;
        let channel = |shift: u32| ((raw.frame_color >> shift) & 0xFF) as f32 / 255.0;
        Some(Self {
            text: Arc::from(text),
            frame: (alpha != 0).then(|| [channel(16), channel(8), channel(0), channel(24)]),
            frame_image,
            chromatic: raw.frame_flags & UMI_TAG_FRAME_CHROMATIC != 0,
            normal: TagState::from_raw(&raw.normal)?,
            sneaking: TagState::from_raw(&raw.sneaking)?,
            pointed: TagState::from_raw(&raw.pointed)?,
        })
    }
}

/// The item drawn in one slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemLook {
    /// Nothing is drawn there.
    Empty,
    /// This item is drawn instead of the real one.
    Item {
        /// Item id.
        id: i16,
        /// Damage (metadata).
        damage: i16,
        /// Raw NBT compound.
        nbt: Option<Arc<[u8]>>,
    },
}

impl ItemLook {
    /// Validates a mod's struct with its NBT already read; `None` for an id
    /// below `-1` or NBT over [`MAX_ITEM_NBT_BYTES`].
    #[must_use]
    pub fn from_raw(raw: &UmiItemLook, nbt: &[u8]) -> Option<Self> {
        if nbt.len() > MAX_ITEM_NBT_BYTES {
            return None;
        }
        match raw.item {
            -1 => Some(Self::Empty),
            id if id >= 0 => Some(Self::Item {
                id,
                damage: raw.damage,
                nbt: (!nbt.is_empty()).then(|| Arc::from(nbt)),
            }),
            _ => None,
        }
    }
}

/// `look_tag` slots, as indices of [`EntityLook::tags`].
pub const TAG_SLOTS: usize = 3;
/// `look_item` slots, as indices of [`EntityLook::items`]: held, feet, legs,
/// chest, head.
pub const ITEM_SLOTS: usize = 5;

/// Everything set for one target.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EntityLook {
    /// Size, opacity and model.
    pub body: Option<BodyLook>,
    /// Main tag, line above, line below.
    pub tags: [Option<TagLook>; TAG_SLOTS],
    /// Held, feet, legs, chest, head.
    pub items: [Option<ItemLook>; ITEM_SLOTS],
}

impl EntityLook {
    fn is_empty(&self) -> bool {
        self.body.is_none()
            && self.tags.iter().all(Option::is_none)
            && self.items.iter().all(Option::is_none)
    }

    /// Lays `other` over `self`: every part `other` sets wins.
    fn overlay(&mut self, other: &Self) {
        if other.body.is_some() {
            self.body = other.body;
        }
        for (mine, theirs) in self.tags.iter_mut().zip(&other.tags) {
            if theirs.is_some() {
                mine.clone_from(theirs);
            }
        }
        for (mine, theirs) in self.items.iter_mut().zip(&other.items) {
            if theirs.is_some() {
                mine.clone_from(theirs);
            }
        }
    }
}

/// One part of a look, for [`ModLooks::set`].
#[derive(Debug, Clone, PartialEq)]
pub enum LookPart {
    /// Size, opacity and model; `None` removes them.
    Body(Option<BodyLook>),
    /// Tag slot `0..TAG_SLOTS`; `None` removes it.
    Tag(usize, Option<TagLook>),
    /// Item slot `0..ITEM_SLOTS`; `None` removes it.
    Item(usize, Option<ItemLook>),
}

/// The looks of one mod.
#[derive(Debug, Default)]
pub(crate) struct ModLooks(Mutex<HashMap<LookTarget, EntityLook>>);

impl ModLooks {
    fn lock(&self) -> MutexGuard<'_, HashMap<LookTarget, EntityLook>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets one part. `false` when the target is new and the mod already has
    /// [`MAX_LOOK_TARGETS`].
    pub(crate) fn set(&self, target: LookTarget, part: LookPart) -> bool {
        let mut looks = self.lock();
        if !looks.contains_key(&target) && looks.len() >= MAX_LOOK_TARGETS {
            // Removing a part of a target without looks changes nothing.
            return matches!(
                part,
                LookPart::Body(None) | LookPart::Tag(_, None) | LookPart::Item(_, None)
            );
        }
        let look = looks.entry(target).or_default();
        match part {
            LookPart::Body(body) => look.body = body,
            LookPart::Tag(slot, tag) => look.tags[slot] = tag,
            LookPart::Item(slot, item) => look.items[slot] = item,
        }
        if look.is_empty() {
            looks.remove(&target);
        }
        true
    }

    pub(crate) fn clear(&self) {
        self.lock().clear();
    }

    /// Lays every look of the mod over `table`.
    fn overlay_into(&self, table: &mut LookTable) {
        for (target, look) in self.lock().iter() {
            let slot = match *target {
                LookTarget::Entity(id) => table.by_entity.entry(id).or_default(),
                LookTarget::Player(uuid) => table.by_player.entry(uuid).or_default(),
            };
            slot.overlay(look);
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.lock().len()
    }
}

/// The looks of every enabled mod, merged in load order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LookTable {
    /// By entity id.
    pub by_entity: HashMap<i32, EntityLook>,
    /// By player UUID.
    pub by_player: HashMap<[u8; 16], EntityLook>,
    /// The screen buttons and the world environment (API 1.8).
    pub screen: ScreenTable,
}

impl LookTable {
    /// Whether no mod set any entity look (the screen table aside).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_entity.is_empty() && self.by_player.is_empty()
    }

    /// The look of the entity `id` (with player UUID `uuid`): what was set for
    /// its id over what was set for its UUID.
    #[must_use]
    pub fn get(&self, id: i32, uuid: Option<[u8; 16]>) -> Option<EntityLook> {
        let by_id = self.by_entity.get(&id);
        let by_uuid = uuid.and_then(|uuid| self.by_player.get(&uuid));
        match (by_uuid, by_id) {
            (None, None) => None,
            (Some(look), None) | (None, Some(look)) => Some(look.clone()),
            (Some(base), Some(over)) => {
                let mut look = base.clone();
                look.overlay(over);
                Some(look)
            }
        }
    }

    pub(crate) fn rebuild<'a>(&mut self, contexts: impl Iterator<Item = &'a ModContext>) {
        self.by_entity.clear();
        self.by_player.clear();
        self.screen.clear();
        for context in contexts.filter(|context| context.is_enabled()) {
            context.looks.overlay_into(self);
            context.screen.overlay_into(context.id(), &mut self.screen);
        }
    }
}

/// What the client last built its table from, to rebuild it only on a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LooksStamp {
    generation: u64,
    enabled: u64,
}

impl LooksStamp {
    pub(crate) fn new(generation: u64, enabled: u64) -> Self {
        Self {
            generation,
            enabled,
        }
    }
}

impl ModContext {
    /// Sets or removes one part of the look of `target`.
    ///
    /// Returns `DENIED` without the `appearance` permission or while the mod is
    /// not enabled, `BUSY` past [`MAX_LOOK_TARGETS`]. Callable from any thread.
    pub fn set_look(&self, target: LookTarget, part: LookPart) -> UmiStatus {
        if !self.permissions().appearance || !self.is_enabled() {
            return UmiStatus::DENIED;
        }
        if !self.looks.set(target, part) {
            return UmiStatus::BUSY;
        }
        self.shared.bump_looks();
        UmiStatus::OK
    }

    /// Forgets every look of the mod. `DENIED` without the `appearance` permission.
    pub fn clear_looks(&self) -> UmiStatus {
        if !self.permissions().appearance {
            return UmiStatus::DENIED;
        }
        self.looks.clear();
        self.shared.bump_looks();
        UmiStatus::OK
    }
}

#[cfg(test)]
mod tests;

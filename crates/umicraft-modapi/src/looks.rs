// SPDX-License-Identifier: MIT OR Apache-2.0

//! Entity looks (API 1.7): how the client draws an entity, kept until changed.

use std::mem::size_of;

use umicraft_modapi_sys::{
    UmiBodyLook, UmiBytes, UmiItemLook, UmiLookTarget, UmiStr, UmiTagLook, UmiTagState,
    UMI_LOOK_MODEL, UMI_LOOK_MODEL_PLAYER, UMI_LOOK_OPACITY, UMI_LOOK_SCALE, UMI_LOOK_SLOT_CHEST,
    UMI_LOOK_SLOT_FEET, UMI_LOOK_SLOT_HEAD, UMI_LOOK_SLOT_HELD, UMI_LOOK_SLOT_LEGS,
    UMI_LOOK_TARGET_ENTITY, UMI_LOOK_TARGET_PLAYER, UMI_TAG_ABOVE, UMI_TAG_BELOW, UMI_TAG_MAIN,
    UMI_TAG_TEAMS_ALWAYS, UMI_TAG_TEAMS_HIDE_OTHER, UMI_TAG_TEAMS_HIDE_OWN, UMI_TAG_TEAMS_NEVER,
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
    /// `0xAARRGGBB` of a one-pixel frame around the tag.
    pub frame: Option<u32>,
    /// While the entity stands.
    pub normal: TagState,
    /// While the entity sneaks.
    pub sneaking: TagState,
    /// While the local player points at the entity.
    pub pointed: TagState,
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
            frame_color: look.frame.unwrap_or(0),
            text: str_view(look.text),
            normal: look.normal.raw(),
            sneaking: look.sneaking.raw(),
            pointed: look.pointed.raw(),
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

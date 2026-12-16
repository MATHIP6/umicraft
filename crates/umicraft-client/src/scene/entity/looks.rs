// SPDX-License-Identifier: MIT OR Apache-2.0

//! The entity looks of the external mods (API 1.7, ADR-0110) applied to one
//! entity while it is meshed: another model and other items through a changed
//! copy of its snapshot, the scale and the offset through its model matrix, the
//! opacity through the translucent pass.
//!
//! Only what is drawn changes: the hitbox, the shadow and the name tag height of
//! the snapshot the game uses stay as they were.

use glam::{Mat4, Vec3};
use umicraft_game::entity::meta::Variant;
use umicraft_game::entity::{EntityItem, EntityKind, EntityRenderSnapshot};
use umicraft_modapi_sys::UMI_LOOK_MODEL_PLAYER;
use umicraft_modhost::{EntityLook, ItemLook};

/// Shift of the opacity bits of a ghost layer in [`umicraft_render::EntityVertex::light`]
/// (see `entity.wgsl`).
const OPACITY_SHIFT: u32 = 19;
/// The opacity bits.
const OPACITY_MASK: u32 = 0xFF << OPACITY_SHIFT;

/// How one entity is drawn this frame.
#[derive(Debug, Clone, Default)]
pub(super) struct Applied {
    /// The snapshot to mesh instead of the real one, when the model or an item
    /// changed.
    pub(super) snapshot: Option<EntityRenderSnapshot>,
    /// Applied after the entity's own model matrix, about its feet.
    pub(super) matrix: Option<Mat4>,
    /// Below 1: translucent at this opacity; 0: not drawn.
    pub(super) opacity: Option<f32>,
}

impl Applied {
    /// What `look` changes for `entity`.
    pub(super) fn new(entity: &EntityRenderSnapshot, look: &EntityLook) -> Self {
        let body = look.body.unwrap_or_default();
        let mut snapshot = None;
        if let Some(model) = body.model {
            if let Some(kind) = model_kind(model.kind) {
                if kind != entity.kind {
                    snapshot = Some(swapped(entity, kind));
                }
            }
        }
        if look.items.iter().any(Option::is_some) {
            let target = snapshot.get_or_insert_with(|| entity.clone());
            for (slot, item) in look.items.iter().enumerate() {
                let Some(item) = item else { continue };
                let drawn = match item {
                    ItemLook::Empty => None,
                    ItemLook::Item { id, damage, nbt } => Some(EntityItem {
                        item_id: *id,
                        damage: *damage,
                        count: 1,
                        nbt: nbt.clone(),
                    }),
                };
                // Slot 0 is the hand; 1 to 4 are boots to helmet, the order of `armor`.
                match slot {
                    0 => target.held = drawn,
                    armor => target.armor[armor - 1] = drawn,
                }
            }
        }
        let offset = body
            .model
            .map_or(Vec3::ZERO, |model| Vec3::from(model.offset));
        let scale = body.scale.map(Vec3::from);
        let matrix = (scale.is_some() || offset != Vec3::ZERO).then(|| {
            let feet = entity.position;
            Mat4::from_translation(feet + offset)
                * Mat4::from_scale(scale.unwrap_or(Vec3::ONE))
                * Mat4::from_translation(-feet)
        });
        Self {
            snapshot,
            matrix,
            opacity: body.opacity.filter(|opacity| *opacity < 1.0),
        }
    }

    /// Whether the model is not drawn at all.
    pub(super) fn hidden(&self) -> bool {
        self.opacity.is_some_and(|opacity| opacity <= 0.0)
    }

    /// The light word of a translucent vertex: the opacity in the ghost bits,
    /// at least one 255th since 0 stands for the spectator's 15 %.
    pub(super) fn ghost_light(&self, light: u32) -> Option<u32> {
        let opacity = self.opacity?;
        let bits = ((opacity * 255.0).round() as u32).clamp(1, 255);
        Some((light & !OPACITY_MASK) | (bits << OPACITY_SHIFT))
    }
}

/// The kind a model id draws, `None` for an id that is not a living mob of 1.8
/// (or the dragon).
fn model_kind(id: i32) -> Option<EntityKind> {
    if id == UMI_LOOK_MODEL_PLAYER {
        return Some(EntityKind::Player);
    }
    let kind = EntityKind::from_mob_type(u8::try_from(id).ok()?);
    // The dragon is drawn from its flight path, which another entity lacks.
    let drawable = kind.is_living() && !matches!(kind, EntityKind::Other(_) | EntityKind::Dragon);
    drawable.then_some(kind)
}

/// `entity` drawn as `kind`, in that kind's default variant, with its own pose.
fn swapped(entity: &EntityRenderSnapshot, kind: EntityKind) -> EntityRenderSnapshot {
    let mut snapshot = entity.clone();
    snapshot.kind = kind;
    snapshot.meta.variant = Variant::None;
    snapshot.mob = Default::default();
    snapshot.horse = None;
    snapshot.flight = None;
    snapshot.squid = Default::default();
    if kind != EntityKind::Player {
        snapshot.profile = None;
    }
    snapshot
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use umicraft_game::entity::EntityId;
    use umicraft_modhost::{BodyLook, ModelLook};

    use super::*;

    fn player() -> EntityRenderSnapshot {
        let mut entity =
            EntityRenderSnapshot::new(EntityId(3), EntityKind::Player, Vec3::new(1.0, 2.0, 3.0));
        entity.held = Some(EntityItem {
            item_id: 276,
            damage: 0,
            count: 1,
            nbt: None,
        });
        entity
    }

    fn body(body: BodyLook) -> EntityLook {
        EntityLook {
            body: Some(body),
            ..EntityLook::default()
        }
    }

    #[test]
    fn a_model_swaps_the_kind_and_an_unknown_one_keeps_it() {
        let pig = body(BodyLook {
            model: Some(ModelLook {
                kind: 90,
                offset: [0.0; 3],
            }),
            ..BodyLook::default()
        });
        let applied = Applied::new(&player(), &pig);
        let snapshot = applied.snapshot.unwrap();
        assert_eq!(snapshot.kind, EntityKind::Pig);
        assert!(snapshot.profile.is_none());
        assert!(applied.matrix.is_none());

        // 1 is not a mob type, 2 is an item: the entity keeps its model.
        for id in [1, 2] {
            let look = body(BodyLook {
                model: Some(ModelLook {
                    kind: id,
                    offset: [0.0; 3],
                }),
                ..BodyLook::default()
            });
            assert!(Applied::new(&player(), &look).snapshot.is_none());
        }
    }

    #[test]
    fn the_scale_is_about_the_feet_and_the_offset_moves_the_model() {
        let look = body(BodyLook {
            scale: Some([2.0, 3.0, 2.0]),
            model: Some(ModelLook {
                kind: UMI_LOOK_MODEL_PLAYER,
                offset: [0.0, 1.0, 0.0],
            }),
            ..BodyLook::default()
        });
        let entity = player();
        let matrix = Applied::new(&entity, &look).matrix.unwrap();
        // The feet only move by the offset; a point a block up goes three up.
        let feet = matrix.transform_point3(entity.position);
        assert!(feet.abs_diff_eq(entity.position + Vec3::Y, 1e-5));
        let head = matrix.transform_point3(entity.position + Vec3::Y);
        assert!(head.abs_diff_eq(entity.position + Vec3::Y * 4.0, 1e-5));
    }

    #[test]
    fn items_replace_or_empty_the_slots() {
        let mut look = EntityLook::default();
        look.items[0] = Some(ItemLook::Empty);
        look.items[4] = Some(ItemLook::Item {
            id: 397,
            damage: 3,
            nbt: Some(Arc::from(&[10u8, 0][..])),
        });
        let snapshot = Applied::new(&player(), &look).snapshot.unwrap();
        assert_eq!(snapshot.held, None);
        assert_eq!(snapshot.armor[3].as_ref().unwrap().item_id, 397);
        assert_eq!(snapshot.armor[0], None);
    }

    #[test]
    fn opacity_goes_to_the_ghost_bits() {
        let faded = Applied::new(
            &player(),
            &body(BodyLook {
                opacity: Some(0.5),
                ..BodyLook::default()
            }),
        );
        assert!(!faded.hidden());
        assert_eq!(faded.ghost_light(0xFF), Some(0xFF | (128 << OPACITY_SHIFT)));
        let gone = Applied::new(
            &player(),
            &body(BodyLook {
                opacity: Some(0.0),
                ..BodyLook::default()
            }),
        );
        assert!(gone.hidden());
        let opaque = Applied::new(
            &player(),
            &body(BodyLook {
                opacity: Some(1.0),
                ..BodyLook::default()
            }),
        );
        assert_eq!(opaque.ghost_light(0), None);
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0

//! A skull worn on the head (MCP `LayerCustomHead` and
//! `TileEntitySkullRenderer.renderSkull`).
//!
//! The helmet slot holds the skull item (id 397); its damage is the type: `0`
//! skeleton, `1` wither skeleton, `2` zombie, `3` player, `4` creeper. The
//! layer scales the skull model by 1.1875 and `renderSkull` turns it back to
//! face forward, so the skull is the head model, 8 pixels cubed (and for the
//! zombie and the player a hat layer 0.25 larger), inflated by 1.1875 about
//! the pivot of the head it sits on.

use glam::{Mat4, Vec3};
use umicraft_game::entity::{EntityKind, EntityRenderSnapshot};
use umicraft_model::entity::child::scale_mesh;
use umicraft_model::entity::{ModelBox, ModelPart, ModelVertex, TextureSlot};

use umicraft_assets::profile_textures::parse_textures_property;
use umicraft_game::item_nbt::ItemDisplay;

use super::skin_layers::{too_far, voxel_hat};
use super::skins::SkinLookup;

use super::mobs::{posed_humanoid_mob, EntityLayer};
use super::player::player_head;

/// The skull item id.
const SKULL: i16 = 397;
/// The damage of a player skull.
const PLAYER_SKULL: i16 = 3;
/// The factor `LayerCustomHead` scales a skull by.
const SKULL_SCALE: f32 = 1.1875;
/// Extra lift of a skull on a villager (`translate(0, 0.0625, 0)` in the scaled frame).
const VILLAGER_LIFT: f32 = 0.0625;

/// The skull layers of `ent`, empty when it wears none or has no head layer.
pub(super) fn skull_layers(
    ent: &EntityRenderSnapshot,
    skins: &dyn SkinLookup,
    camera: Option<Vec3>,
) -> Vec<EntityLayer> {
    let Some(skull) = ent.armor[3].as_ref().filter(|item| item.item_id == SKULL) else {
        return Vec::new();
    };
    let (head, scale) = match ent.kind {
        EntityKind::Player => (player_head(ent), 1.0),
        EntityKind::Zombie
        | EntityKind::Skeleton
        | EntityKind::ZombiePigman
        | EntityKind::ArmorStand => match posed_humanoid_mob(ent) {
            Some(mob) => (mob.model.head, mob.scale),
            None => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    let (mut slot, humanoid) = skull_texture(skull.damage);
    if skull.damage == PLAYER_SKULL {
        let textures = skull
            .nbt
            .as_deref()
            .and_then(|nbt| ItemDisplay::from_nbt(nbt).skull_textures);
        if let Some(owner) = textures.and_then(|value| owner_skin_slot(&value, skins)) {
            slot = owner;
        }
    }
    let lift = if ent.meta.is_zombie_villager() {
        VILLAGER_LIFT * SKULL_SCALE
    } else {
        0.0
    };
    let mut part = skull_part(head.pivot, humanoid);
    part.rotation = head.rotation;
    let root = Mat4::from_scale(Vec3::splat(1.0 / 16.0));
    let near = skins
        .skin_layers()
        .is_some_and(|settings| !too_far(settings, ent.position, camera));
    let voxels = (skull.damage == PLAYER_SKULL && near)
        .then(|| {
            // As the flat skull below: inflated, lifted, then scaled.
            let place = Mat4::from_scale(Vec3::splat(scale)) * skull_place(head.pivot, lift);
            voxel_hat(&mut part, (place, root), slot, skins)
        })
        .flatten();
    let mut vertices = skull_mesh(&part, root, skull_place(head.pivot, lift));
    scale_mesh(&mut vertices, scale);
    let mut layer = EntityLayer::new(slot, vertices);
    layer.voxels = voxels;
    vec![layer]
}

/// The skin slot of a skull owner whose `textures` property is `value`
/// (base64 JSON), once the download is ready.
///
/// `TileEntitySkullRenderer` would ask the session server for a bare name;
/// this only uses the textures the server sent with the owner. Shared by the
/// worn skull and the placed one.
pub(crate) fn owner_skin_slot(value: &str, skins: &dyn SkinLookup) -> Option<TextureSlot> {
    let url = parse_textures_property(value).ok()?.skin?;
    skins.skin(&url).map(TextureSlot::Skin)
}

/// The texture of a skull type and whether its model is the humanoid head
/// (64 x 64 with a hat layer) rather than the plain skull (64 x 32).
pub(crate) fn skull_texture(skull_type: i16) -> (TextureSlot, bool) {
    match skull_type {
        1 => (TextureSlot::SkeletonWither, false),
        2 => (TextureSlot::Zombie, true),
        // A player skull wears the default skin unless the owner's skin is
        // known (see [`owner_skin_slot`]).
        3 => (TextureSlot::Steve, true),
        4 => (TextureSlot::Creeper, false),
        _ => (TextureSlot::Skeleton, false),
    }
}

/// The head of a skull model (MCP `ModelSkeletonHead`, `ModelHumanoidHead`)
/// pivoting at `pivot`: the 8 pixel cube, and for the humanoid head the hat
/// layer 0.25 larger. The boxes are y-up, as the rest of the crate's models.
pub(crate) fn skull_part(pivot: [f32; 3], humanoid: bool) -> ModelPart {
    let texture = if humanoid { [64.0, 64.0] } else { [64.0, 32.0] };
    let mut part = ModelPart::new(pivot).with_box(ModelBox::new(
        [-4.0, 0.0, -4.0],
        [8.0, 8.0, 8.0],
        [0.0, 0.0],
        texture,
        0.0,
    ));
    if humanoid {
        part = part.with_box(ModelBox::new(
            [-4.0, 0.0, -4.0],
            [8.0, 8.0, 8.0],
            [32.0, 0.0],
            texture,
            0.25,
        ));
    }
    part
}

/// Where `LayerCustomHead` puts a skull on a head: inflated by
/// [`SKULL_SCALE`] about the pivot of the head and lifted by `lift` blocks.
fn skull_place(pivot: [f32; 3], lift: f32) -> Mat4 {
    let pivot = Vec3::from(pivot) / 16.0;
    Mat4::from_translation(pivot + Vec3::new(0.0, lift, 0.0))
        * Mat4::from_scale(Vec3::splat(SKULL_SCALE))
        * Mat4::from_translation(-pivot)
}

/// The skull model `part` (MCP `ModelSkeletonHead`, `ModelHumanoidHead`),
/// turned like the head it sits on and put there by `place`.
fn skull_mesh(part: &ModelPart, root: Mat4, place: Mat4) -> Vec<ModelVertex> {
    let mut vertices = Vec::new();
    part.emit(root, &mut vertices);
    for vertex in &mut vertices {
        vertex.position = place
            .transform_point3(Vec3::from(vertex.position))
            .to_array();
    }
    vertices
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::entity::skins::NoSkins;
    use umicraft_game::entity::{EntityId, EntityItem};

    fn wearing(kind: EntityKind, skull_type: i16) -> EntityRenderSnapshot {
        let mut ent = EntityRenderSnapshot::new(EntityId(1), kind, glam::Vec3::ZERO);
        ent.armor[3] = Some(EntityItem {
            item_id: SKULL,
            damage: skull_type,
            count: 1,
            nbt: None,
        });
        ent
    }

    fn slot_of(ent: &EntityRenderSnapshot) -> Option<TextureSlot> {
        skull_layers(ent, &NoSkins, None)
            .first()
            .map(|layer| layer.slot)
    }

    /// The NBT of a player skull whose owner carries the textures property
    /// `{"textures":{"SKIN":{"url":"http://t/skin"}}}`.
    fn owner_nbt() -> std::sync::Arc<[u8]> {
        let value = "eyJ0ZXh0dXJlcyI6eyJTS0lOIjp7InVybCI6Imh0dHA6Ly90L3NraW4ifX19";
        let mut nbt = vec![10, 0, 0, 10, 0, 10];
        nbt.extend(b"SkullOwner");
        nbt.extend([10, 0, 10]);
        nbt.extend(b"Properties");
        nbt.extend([9, 0, 8]);
        nbt.extend(b"textures");
        nbt.extend([10, 0, 0, 0, 1, 8, 0, 5]);
        nbt.extend(b"Value");
        nbt.extend((value.len() as u16).to_be_bytes());
        nbt.extend(value.as_bytes());
        // The texture, Properties, SkullOwner and the root.
        nbt.extend([0, 0, 0, 0]);
        nbt.into()
    }

    #[test]
    fn a_player_skull_wears_the_skin_of_its_owner_once_downloaded() {
        struct Ready;
        impl SkinLookup for Ready {
            fn skin(&self, url: &str) -> Option<u32> {
                (url == "http://t/skin").then_some(7)
            }
            fn cape(&self, _url: &str) -> Option<u32> {
                None
            }
        }
        let mut ent = wearing(EntityKind::Player, 3);
        ent.armor[3].as_mut().unwrap().nbt = Some(owner_nbt());
        assert_eq!(
            skull_layers(&ent, &Ready, None)[0].slot,
            TextureSlot::Skin(7),
            "the owner skin"
        );
        // Not downloaded yet, or no textures: the default skin.
        assert_eq!(
            skull_layers(&ent, &NoSkins, None)[0].slot,
            TextureSlot::Steve
        );
        let bare = wearing(EntityKind::Player, 3);
        assert_eq!(
            skull_layers(&bare, &Ready, None)[0].slot,
            TextureSlot::Steve
        );
    }

    #[test]
    fn each_skull_type_uses_the_texture_of_its_mob() {
        let types = [
            (0, TextureSlot::Skeleton),
            (1, TextureSlot::SkeletonWither),
            (2, TextureSlot::Zombie),
            (3, TextureSlot::Steve),
            (4, TextureSlot::Creeper),
        ];
        for (skull_type, slot) in types {
            assert_eq!(
                slot_of(&wearing(EntityKind::Player, skull_type)),
                Some(slot)
            );
        }
    }

    #[test]
    fn only_a_skull_in_the_helmet_slot_of_a_biped_is_drawn() {
        let mut player = wearing(EntityKind::Player, 0);
        player.armor[3].as_mut().expect("skull").item_id = 306;
        assert!(
            skull_layers(&player, &NoSkins, None).is_empty(),
            "an iron helmet"
        );
        assert!(skull_layers(&wearing(EntityKind::Cow, 0), &NoSkins, None).is_empty());
        assert!(skull_layers(&wearing(EntityKind::Giant, 0), &NoSkins, None).is_empty());
        assert!(!skull_layers(&wearing(EntityKind::Skeleton, 0), &NoSkins, None).is_empty());
        assert!(!skull_layers(&wearing(EntityKind::Zombie, 2), &NoSkins, None).is_empty());
    }

    #[test]
    fn a_humanoid_skull_has_the_hat_layer_and_the_others_do_not() {
        let boxes = |skull_type| {
            skull_layers(&wearing(EntityKind::Player, skull_type), &NoSkins, None)[0]
                .vertices
                .len()
                / 36
        };
        assert_eq!(boxes(0), 1);
        assert_eq!(boxes(3), 2);
    }

    #[test]
    fn the_skull_is_a_little_larger_than_the_head_and_sits_on_its_pivot() {
        let player = wearing(EntityKind::Player, 0);
        let head = player_head(&player);
        let vertices = &skull_layers(&player, &NoSkins, None)[0].vertices;
        let width = |axis: usize| {
            let values = vertices.iter().map(|v| v.position[axis]);
            values.clone().fold(f32::MIN, f32::max) - values.fold(f32::MAX, f32::min)
        };
        // 8 pixels scaled by 1.1875 is 0.59375 of a block, a little more than
        // the 0.5 of the head.
        assert!(
            (width(0) - 8.0 * SKULL_SCALE / 16.0).abs() < 0.02,
            "{}",
            width(0)
        );
        let bottom = vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::MAX, f32::min);
        assert!((bottom - head.pivot[1] / 16.0).abs() < 0.05, "{bottom}");
    }
}

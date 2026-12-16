// SPDX-License-Identifier: MIT OR Apache-2.0

//! Entity meshing and rendering resources.
//!
//! - [`textures`]: the texture registry and its GPU upload.
//! - [`mobs`]: one builder per mob family, mapping a snapshot to mesh layers.
//! - [`player`]: the posed player model, shared with held items.
//! - `skins`: the downloads of player skins and capes.
//! - `capes`: the third-party capes of the Capes mod (ADR-0081).
//! - [`pose`]: the humanoid pose of a snapshot.
//! - [`transform`]: where a model stands, turns, falls and sleeps.
//! - [`hand`]: the first-person arm.
//! - `skin_layers`: the voxel outer layers of the 3D Skin Layers mod
//!   (ADR-0106).
//!
//! Adding a new mob requires three steps:
//! 1. Add a [`TextureSlot`] variant in `umicraft-model`.
//! 2. Add an entry in `textures::texture_specs` with the jar path and fallback.
//! 3. Add the kind to the matching family builder in [`mobs`].

mod animals;
mod appearance;
mod armor;
mod armor_stand;
mod arrows;
mod banner_cache;
mod bolt;
mod capes;
mod creatures;
pub(crate) mod cull;
mod custom_models;
mod dragon_beam;
mod dragon_death;
#[cfg(test)]
mod far_origin_tests;
mod fire;
pub(crate) mod fishing;
mod glow;
mod guardian_beam;
mod hand;
mod horse_coat;
mod looks;
mod marks;
mod mobs;
mod mushrooms;
mod paintings;
mod player;
mod pose;
mod random_entities;
mod rope;
mod shadow;
mod skin_layers;
mod skins;
mod skull;
mod small_models;
mod specs;
mod textures;
mod tnt_flash;
mod transform;
mod variants;
pub(crate) mod vehicles;
mod xp;

use std::collections::HashMap;

use glam::{Mat4, Vec3};
use umicraft_game::entity::{EntityKind, EntityRenderSnapshot};
use umicraft_model::entity::{BipedStyle, ModelVertex, TextureSlot};
use umicraft_modhost::LookTable;
use umicraft_render::{mask_vertex, EntityVertex};

pub(crate) use animals::WITCH_SCALE;
pub use capes::{CapeSettings, OwnCape};
pub use cull::CullView;
pub use hand::hand_vertices;
pub(crate) use marks::EntityMarks;
pub(crate) use mobs::posed_humanoid_mob;
pub(crate) use player::{player_head, posed_player};
pub(crate) use pose::arm_pose;
pub(crate) use skin_layers::{too_far, voxel_hat};
pub use skin_layers::{MemorySkins, SkinLayerSettings};
pub(crate) use skins::head_face;
#[cfg(test)]
pub(crate) use skins::NoSkins;
pub(crate) use skins::SkinLookup;
pub(crate) use skull::{owner_skin_slot, skull_part, skull_texture};
pub use textures::{load_or_fallback, procedural_dirt_texture, EntityImages, EntityTextures};
pub(crate) use transform::{body_matrix, part_frame, x_mirror};

/// Meshes entity snapshots into batched vertex lists grouped by [`TextureSlot`].
#[must_use]
pub fn mesh_entities(
    snapshots: &[EntityRenderSnapshot],
) -> HashMap<TextureSlot, Vec<EntityVertex>> {
    mesh_entities_with(
        &mut HashMap::new(),
        snapshots,
        &skins::NoSkins,
        Eye::default(),
        Viewer::default(),
        None,
        (&EntityMarks::default(), &LookTable::default()),
    )
    .solid
}

/// [`mesh_entities`] into a caller-provided map.
pub fn mesh_entities_into(
    snapshots: &[EntityRenderSnapshot],
    out: &mut HashMap<TextureSlot, Vec<EntityVertex>>,
) {
    *out = mesh_entities(snapshots);
}

/// [`mesh_entities`] with the skin and the 3D Skin Layers settings of `skins`,
/// seen from `camera`: for the benchmark and the screenshots. The voxels go to
/// `voxels`, whose buffers a caller keeps from one frame to the next.
#[must_use]
pub fn mesh_entities_with_skins(
    voxels: &mut HashMap<TextureSlot, Vec<EntityVertex>>,
    snapshots: &[EntityRenderSnapshot],
    skins: &MemorySkins,
    camera: Vec3,
) -> HashMap<TextureSlot, Vec<EntityVertex>> {
    let eye = Eye {
        position: camera,
        ..Eye::default()
    };
    let viewer = Viewer {
        camera: Some(camera),
        ..Viewer::default()
    };
    let marks = EntityMarks::default();
    mesh_entities_with(
        voxels,
        snapshots,
        skins,
        eye,
        viewer,
        None,
        (&marks, &LookTable::default()),
    )
    .solid
}

/// The camera of the frame: where it is and where it looks (radians, in the
/// convention of `umicraft_render::Camera`), which the sprites face and the
/// first-person rod hangs from.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Eye {
    /// The position, in the space of the snapshots.
    pub(super) position: Vec3,
    /// The yaw.
    pub(super) yaw: f32,
    /// The pitch.
    pub(super) pitch: f32,
    /// The swing progress of the first-person arm (`HandPose::swing`).
    pub(super) hand_swing: f32,
}

/// What the viewer's own state and settings change in the meshes.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Viewer {
    /// Whether the local player is a spectator, who sees invisible entities
    /// as ghosts.
    pub(super) spectator: bool,
    /// The pose of the players: 1.8, or 1.7 with the 1.7 Animations mod.
    pub(super) style: BipedStyle,
    /// Where the world is seen from, which the level of detail of the 3D
    /// Skin Layers depends on; `None` in the inventory preview.
    pub(super) camera: Option<Vec3>,
}

/// The meshes of a frame: the lit entities, and the glowing layers that are
/// added over them.
#[derive(Default)]
pub(crate) struct MeshedEntities {
    pub(crate) solid: HashMap<TextureSlot, Vec<EntityVertex>>,
    pub(crate) additive: HashMap<TextureSlot, Vec<EntityVertex>>,
    /// The glint of armour, drawn only where the armour is.
    pub(crate) glint: HashMap<TextureSlot, Vec<EntityVertex>>,
    /// The invisible entities a spectator sees, drawn translucent.
    ghost: HashMap<TextureSlot, Vec<EntityVertex>>,
    /// The guardian beams, opaque and coloured by their tint.
    tinted: HashMap<TextureSlot, Vec<EntityVertex>>,
    /// The shadows under the entities.
    pub(crate) shadows: HashMap<TextureSlot, Vec<EntityVertex>>,
    /// The models of the entities the mods marked, as mask vertices: depth-tested
    /// ones first, then those drawn through the world (API 1.4).
    pub(crate) mask: [HashMap<TextureSlot, Vec<EntityVertex>>; 2],
    /// How many entities the mask holds.
    pub(crate) marked: u32,
}

/// [`mesh_entities`] with the downloaded skins and capes of players.
pub(super) fn mesh_entities_with(
    // The voxels of the lit players (ADR-0106): emptied here, filled apart from
    // `solid` so that a frame reuses their large buffers.
    voxel_batches: &mut HashMap<TextureSlot, Vec<EntityVertex>>,
    snapshots: &[EntityRenderSnapshot],
    skins: &dyn skins::SkinLookup,
    eye: Eye,
    viewer: Viewer,
    view: Option<CullView>,
    // What the external mods change: the marks of the entity mask (API 1.4) and
    // the looks (API 1.7).
    (marks, looks): (&EntityMarks, &LookTable),
) -> MeshedEntities {
    let (camera, view_yaw, view_pitch) = (eye.position, eye.yaw, eye.pitch);
    let mut solid: HashMap<TextureSlot, Vec<EntityVertex>> = HashMap::new();
    let mut additive: HashMap<TextureSlot, Vec<EntityVertex>> = HashMap::new();
    let mut glint: HashMap<TextureSlot, Vec<EntityVertex>> = HashMap::new();
    let mut ghost: HashMap<TextureSlot, Vec<EntityVertex>> = HashMap::new();
    let mut tinted: HashMap<TextureSlot, Vec<EntityVertex>> = HashMap::new();
    let mut shadows: HashMap<TextureSlot, Vec<EntityVertex>> = HashMap::new();
    let mut mask: [HashMap<TextureSlot, Vec<EntityVertex>>; 2] = Default::default();
    let mut marked = 0;

    let vanilla_fire;
    let fire_strips = match skins.fire_strips() {
        Some(strips) => strips,
        None => {
            vanilla_fire = fire::FireStrips::default();
            &vanilla_fire
        }
    };
    voxel_batches.values_mut().for_each(Vec::clear);
    for ent in snapshots {
        // A beam can be in view while its guardian is not
        // (`RenderGuardian.shouldRender`).
        guardian_beam::add_beam(&mut tinted, ent);
        // What the player cannot see is not meshed; `snapshots` stays whole for the
        // entities that read another one (a bobber, a leash, a crystal beam).
        if view.is_some_and(|view| cull::out_of_view(ent, view)) {
            continue;
        }
        // The looks of the external mods (API 1.7): another model or other items
        // through a changed snapshot, the scale through the matrix, the opacity
        // through the translucent pass.
        let applied = if looks.is_empty() {
            None
        } else {
            looks
                .get(ent.id.0, ent.uuid)
                .map(|look| looks::Applied::new(ent, &look))
        };
        let drawn = applied
            .as_ref()
            .and_then(|applied| applied.snapshot.as_ref())
            .unwrap_or(ent);
        let mut matrix = transform::model_matrix(drawn);
        if let Some(extra) = applied.as_ref().and_then(|applied| applied.matrix) {
            matrix = extra * matrix;
        }
        let xform = MatrixTransform::new(matrix);
        let light = entity_light(ent);
        let mark = marks.get(ent.id);
        marked += u32::from(mark.is_some());
        let layers = if applied.as_ref().is_some_and(looks::Applied::hidden) {
            Vec::new()
        } else {
            mobs::build_entity_layers_for(drawn, skins, viewer)
        };
        for layer in layers {
            if let Some(glow) = layer.glow {
                let word = glow.light_word();
                let target = if glow.equal_depth {
                    &mut glint
                } else {
                    &mut additive
                };
                let dest = target.entry(layer.slot).or_default();
                dest.reserve(layer.vertices.len());
                dest.extend(layer.vertices.into_iter().map(|mut vertex| {
                    vertex.uv = glow.uv.apply(vertex.uv);
                    xform.transform(vertex, word)
                }));
                continue;
            }
            let light = light | dye_bits(layer.dye) | (u32::from(layer.cutoff) << CUTOFF_SHIFT);
            let faded = applied
                .as_ref()
                .and_then(|applied| applied.ghost_light(light));
            let (target, light) = match faded {
                Some(light) => (&mut ghost, light),
                None if layer.translucent => (&mut ghost, light),
                None => (&mut solid, light),
            };
            let dest = target.entry(layer.slot).or_default();
            dest.reserve(layer.vertices.len());
            let start = dest.len();
            dest.extend(
                layer
                    .vertices
                    .into_iter()
                    .map(|vertex| xform.transform(vertex, light)),
            );
            if let Some(mark) = mark {
                mask[usize::from(mark.through_walls)]
                    .entry(layer.slot)
                    .or_default()
                    .extend(
                        dest[start..]
                            .iter()
                            .map(|&vertex| mask_vertex(vertex, mark.color)),
                    );
            }
            if let Some(voxels) = &layer.voxels {
                let dest = if layer.translucent || faded.is_some() {
                    dest
                } else {
                    voxel_batches.entry(layer.slot).or_default()
                };
                voxels.append(&matrix, viewer.camera, light, dest);
            }
        }
        fire::add_fire(&mut solid, ent, view_yaw, fire_strips);
        arrows::add_flying_arrow(&mut solid, ent, light);
        vehicles::add_vehicle(&mut solid, ent, light);
        xp::add_xp_orb(&mut solid, ent, light, view_yaw, view_pitch);
        paintings::add_painting(&mut solid, ent, light);
        small_models::add_small_model(&mut solid, ent, light);
        bolt::add_lightning(&mut additive, ent);
        tnt_flash::add_flash(&mut additive, ent);
        rope::add_leash(&mut solid, ent);
        dragon_beam::add_beam(&mut solid, ent, snapshots);
        fishing::add_bobber(&mut solid, ent, snapshots, light, eye);
        shadow::add_shadow(&mut shadows, ent, camera);
    }

    MeshedEntities {
        solid,
        additive,
        glint,
        ghost,
        tinted,
        shadows,
        mask,
        marked,
    }
}

/// One vertex through a model matrix.
fn transform_vertex(mv: ModelVertex, matrix: &Mat4, light: u32) -> EntityVertex {
    MatrixTransform::new(*matrix).transform(mv, light)
}

/// Bit of [`EntityVertex::light`] that tints the vertex red, as the hurt and
/// death flash does (read by `entity.wgsl`).
const HURT_BIT: u32 = 1 << 8;
/// Shift of the 4-bit white flash level (the fusing creeper).
const FLASH_SHIFT: u32 = 9;
/// Bit that enables the dye tint, and the shift of its 4-bit colour.
const DYE_BIT: u32 = 1 << 13;
const DYE_SHIFT: u32 = 14;
/// Shift of the 5-bit alpha cutoff of a dissolving layer.
const CUTOFF_SHIFT: u32 = 27;

/// Full block and sky light (`15728880` in the reference).
const FULL_LIGHT: u32 = 0x0000_00FF;

/// Whether the entity ignores the world light: the wither, the blaze and the
/// magma cube return the full light from `getBrightnessForRender`.
fn lights_itself(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Wither | EntityKind::Blaze | EntityKind::MagmaCube
    )
}

/// The block and sky light nibbles of an entity's vertices: the light of the
/// block it stands in (MCP `Entity.getBrightnessForRender`).
fn world_light_bits(entity: &EntityRenderSnapshot) -> u32 {
    if lights_itself(entity.kind) {
        return FULL_LIGHT;
    }
    u32::from(entity.light.block.min(15)) | (u32::from(entity.light.sky.min(15)) << 4)
}

/// The packed light of an entity's vertices: light, hurt tint and creeper
/// flash.
fn entity_light(entity: &EntityRenderSnapshot) -> u32 {
    let hurt = if entity.hurt { HURT_BIT } else { 0 };
    world_light_bits(entity) | hurt | (flash_level(entity.fuse_flash) << FLASH_SHIFT)
}

/// The white flash of a creeper as a level `0..=15`: it blinks, white every
/// other tenth of the fuse (MCP `RenderCreeper.getColorMultiplier`).
fn flash_level(fuse_flash: f32) -> u32 {
    if fuse_flash <= 0.0 || (fuse_flash * 10.0) as i32 % 2 == 0 {
        return 0;
    }
    (fuse_flash.min(1.0) * 15.0).round() as u32
}

/// The dye tint bits of a layer.
fn dye_bits(dye: Option<u8>) -> u32 {
    dye.map_or(0, |color| DYE_BIT | (u32::from(color & 15) << DYE_SHIFT))
}

struct MatrixTransform {
    matrix: Mat4,
    inv_normal_scale: Option<f32>,
}

impl MatrixTransform {
    fn new(matrix: Mat4) -> Self {
        let sx2 = matrix.x_axis.truncate().length_squared();
        let sy2 = matrix.y_axis.truncate().length_squared();
        let sz2 = matrix.z_axis.truncate().length_squared();
        let inv_normal_scale = if (sx2 - sy2).abs() < 1e-4 && (sx2 - sz2).abs() < 1e-4 && sx2 > 1e-6
        {
            Some(1.0 / sx2.sqrt())
        } else {
            None
        };
        Self {
            matrix,
            inv_normal_scale,
        }
    }

    #[inline(always)]
    fn transform(&self, mv: ModelVertex, light: u32) -> EntityVertex {
        let position = self
            .matrix
            .transform_point3(Vec3::from(mv.position))
            .to_array();
        let normal = match self.inv_normal_scale {
            Some(inv_scale) => {
                (self.matrix.transform_vector3(Vec3::from(mv.normal)) * inv_scale).to_array()
            }
            None => self
                .matrix
                .transform_vector3(Vec3::from(mv.normal))
                .normalize_or_zero()
                .to_array(),
        };
        EntityVertex {
            position,
            normal,
            uv: mv.uv,
            light,
        }
    }
}

#[cfg(test)]
mod light_tests {
    use super::*;

    #[test]
    fn the_flash_blinks_and_grows_with_the_fuse() {
        assert_eq!(flash_level(0.0), 0);
        assert_eq!(flash_level(0.05), 0, "the first tenth is dark");
        assert!(flash_level(0.15) > 0, "the second tenth is white");
        assert_eq!(flash_level(0.25), 0);
        assert_eq!(flash_level(0.95), 14);
    }

    #[test]
    fn a_dye_is_packed_above_the_hurt_and_flash_bits() {
        assert_eq!(dye_bits(None), 0);
        assert_eq!(dye_bits(Some(0)), DYE_BIT);
        assert_eq!(dye_bits(Some(14)), DYE_BIT | (14 << DYE_SHIFT));
        let entity = EntityRenderSnapshot::new(
            umicraft_game::entity::EntityId(1),
            umicraft_game::entity::EntityKind::Sheep,
            Vec3::ZERO,
        );
        assert_eq!(entity_light(&entity) & !0xFF, 0);
    }
}

#[cfg(test)]
mod world_light_tests {
    use super::*;
    use umicraft_game::entity::EntityId;
    use umicraft_world::LightLevel;

    fn entity(kind: EntityKind, light: LightLevel) -> EntityRenderSnapshot {
        let mut entity = EntityRenderSnapshot::new(EntityId(1), kind, Vec3::ZERO);
        entity.light = light;
        entity
    }

    #[test]
    fn a_mob_is_lit_by_the_block_it_stands_in() {
        let dark = entity(EntityKind::Zombie, LightLevel::DARK);
        assert_eq!(entity_light(&dark) & 0xFF, 0);
        let lamp = entity(EntityKind::Zombie, LightLevel { block: 7, sky: 3 });
        assert_eq!(entity_light(&lamp) & 0xFF, 7 | (3 << 4));
        let day = entity(EntityKind::Zombie, LightLevel::FULL_SKY);
        assert_eq!(entity_light(&day) & 0xFF, 15 << 4);
    }

    #[test]
    fn the_wither_the_blaze_and_the_magma_cube_ignore_the_world_light() {
        for kind in [EntityKind::Wither, EntityKind::Blaze, EntityKind::MagmaCube] {
            assert_eq!(entity_light(&entity(kind, LightLevel::DARK)) & 0xFF, 0xFF);
        }
        assert_eq!(
            entity_light(&entity(EntityKind::Creeper, LightLevel::DARK)) & 0xFF,
            0
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use umicraft_game::entity::{EntityFlags, EntityId, EntityKind};

    /// A zombie (id 1) and a cow (id 2), as the store snapshots them.
    fn zombie_and_cow() -> Vec<EntityRenderSnapshot> {
        let mut store = umicraft_game::entity::EntityStore::new();
        for (id, mob_type) in [(1, 54), (2, 92)] {
            store.spawn_mob(
                EntityId(id),
                mob_type,
                glam::DVec3::new(f64::from(id) * 3.0, 64.0, 0.0),
                0.0,
                0.0,
                0.0,
                Vec3::ZERO,
                EntityFlags::default(),
            );
        }
        store.snapshots(1.0)
    }

    #[test]
    fn a_marked_entity_is_meshed_again_into_its_side_of_the_mask() {
        let snapshots = zombie_and_cow();
        let mut marks = EntityMarks::default();
        marks.set(&[umicraft_modhost::Highlight {
            entity: 1,
            color: [1.0, 0.0, 0.0, 1.0],
            through_walls: true,
        }]);
        let meshed = mesh_entities_with(
            &mut HashMap::new(),
            &snapshots,
            &skins::NoSkins,
            Eye::default(),
            Viewer::default(),
            None,
            (&marks, &LookTable::default()),
        );
        assert_eq!(meshed.marked, 1);
        assert!(meshed.mask[0].is_empty(), "nothing depth-tested");
        let zombie = &meshed.mask[1][&TextureSlot::Zombie];
        assert_eq!(zombie.len(), meshed.solid[&TextureSlot::Zombie].len());
        assert!(zombie
            .iter()
            .zip(&meshed.solid[&TextureSlot::Zombie])
            .all(|(mask, solid)| mask.position == solid.position && mask.uv == solid.uv));
        assert!(zombie.iter().all(|vertex| vertex.normal == [1.0, 0.0, 0.0]));
        assert!(
            !meshed.mask[1].contains_key(&TextureSlot::Cow),
            "the cow is not marked"
        );
        let unmarked = mesh_entities_with(
            &mut HashMap::new(),
            &snapshots,
            &skins::NoSkins,
            Eye::default(),
            Viewer::default(),
            None,
            (&EntityMarks::default(), &LookTable::default()),
        );
        assert_eq!(unmarked.marked, 0);
        assert!(unmarked.mask.iter().all(HashMap::is_empty));
    }

    fn meshed_with(looks: &LookTable) -> MeshedEntities {
        mesh_entities_with(
            &mut HashMap::new(),
            &zombie_and_cow(),
            &skins::NoSkins,
            Eye::default(),
            Viewer::default(),
            None,
            (&EntityMarks::default(), looks),
        )
    }

    fn look(body: umicraft_modhost::BodyLook) -> umicraft_modhost::EntityLook {
        umicraft_modhost::EntityLook {
            body: Some(body),
            ..Default::default()
        }
    }

    #[test]
    fn looks_fade_hide_and_swap_the_model_of_their_entity_only() {
        let plain = meshed_with(&LookTable::default());
        let zombie_vertices = plain.solid[&TextureSlot::Zombie].len();

        let mut looks = LookTable::default();
        looks.by_entity.insert(
            1,
            look(umicraft_modhost::BodyLook {
                opacity: Some(0.5),
                ..Default::default()
            }),
        );
        let faded = meshed_with(&looks);
        assert!(!faded.solid.contains_key(&TextureSlot::Zombie));
        let ghost = &faded.ghost[&TextureSlot::Zombie];
        assert_eq!(ghost.len(), zombie_vertices);
        assert!(ghost.iter().all(|vertex| (vertex.light >> 19) & 255 == 128));
        assert_eq!(
            faded.solid[&TextureSlot::Cow].len(),
            plain.solid[&TextureSlot::Cow].len()
        );

        looks.by_entity.insert(
            1,
            look(umicraft_modhost::BodyLook {
                opacity: Some(0.0),
                ..Default::default()
            }),
        );
        let hidden = meshed_with(&looks);
        assert!(!hidden.solid.contains_key(&TextureSlot::Zombie));
        assert!(!hidden.ghost.contains_key(&TextureSlot::Zombie));

        // The cow (id 2) drawn as a pig (mob type 90).
        looks.by_entity.clear();
        looks.by_entity.insert(
            2,
            look(umicraft_modhost::BodyLook {
                model: Some(umicraft_modhost::ModelLook {
                    kind: 90,
                    offset: [0.0; 3],
                }),
                ..Default::default()
            }),
        );
        let swapped = meshed_with(&looks);
        assert!(!swapped.solid.contains_key(&TextureSlot::Cow));
        assert!(swapped.solid.contains_key(&TextureSlot::Pig));
    }

    #[test]
    fn empty_snapshots_produce_empty_batches() {
        let batches = mesh_entities(&[]);
        assert!(batches.is_empty());
    }

    #[test]
    fn live_entities_mesh_into_their_respective_batches() {
        let snapshots = [
            EntityRenderSnapshot {
                id: EntityId(1),
                kind: EntityKind::Player,
                light: umicraft_world::LightLevel::FULL_SKY,
                origin: glam::DVec3::ZERO,
                position: Vec3::new(10.0, 64.0, 10.0),
                yaw: 0.0,
                body_yaw: 0.0,
                pitch: 0.0,
                head_yaw: 0.0,
                limb_swing: 0.5,
                limb_swing_amount: 0.3,
                swing_progress: 0.0,
                fuse_flash: 0.0,
                hurt: false,
                death_time: 0.0,
                bed: None,
                meta: Default::default(),
                cape: Default::default(),
                name_tag: None,
                profile: None,
                uuid: Some([0; 16]),
                held: None,
                armor: [None, None, None, None],
                spectator: false,
                object_data: 0,
                shadow: Default::default(),
                item: None,
                age: 0.0,
                frame_direction: 0,
                frame_rotation: 0,
                use_ticks: 0,
                fishing: false,
                riding: false,
                leash: None,
                beam: None,
                flight: None,
                squish: 0.0,
                squid: Default::default(),
                horse: None,
                mob: umicraft_game::entity::MobPose::None,
                ridden: false,
                block_lights: std::sync::Arc::default(),
                tied_to_hand: false,
                local: false,
                ghost_visible: false,
                flags: EntityFlags::new(0, 0x7F),
            },
            EntityRenderSnapshot {
                id: EntityId(2),
                kind: EntityKind::Zombie,
                light: umicraft_world::LightLevel::FULL_SKY,
                origin: glam::DVec3::ZERO,
                position: Vec3::new(12.0, 64.0, 10.0),
                yaw: 90.0,
                body_yaw: 90.0,
                pitch: 0.0,
                head_yaw: 90.0,
                limb_swing: 0.0,
                limb_swing_amount: 0.0,
                swing_progress: 0.0,
                fuse_flash: 0.0,
                hurt: false,
                death_time: 0.0,
                bed: None,
                meta: Default::default(),
                cape: Default::default(),
                name_tag: None,
                profile: None,
                uuid: None,
                held: None,
                armor: [None, None, None, None],
                spectator: false,
                object_data: 0,
                shadow: Default::default(),
                item: None,
                age: 0.0,
                frame_direction: 0,
                frame_rotation: 0,
                use_ticks: 0,
                fishing: false,
                riding: false,
                leash: None,
                beam: None,
                flight: None,
                squish: 0.0,
                squid: Default::default(),
                horse: None,
                mob: umicraft_game::entity::MobPose::None,
                ridden: false,
                block_lights: std::sync::Arc::default(),
                tied_to_hand: false,
                local: false,
                ghost_visible: false,
                flags: EntityFlags::default(),
            },
            EntityRenderSnapshot {
                id: EntityId(3),
                kind: EntityKind::Cow,
                light: umicraft_world::LightLevel::FULL_SKY,
                origin: glam::DVec3::ZERO,
                position: Vec3::new(14.0, 64.0, 10.0),
                yaw: 180.0,
                body_yaw: 180.0,
                pitch: 0.0,
                head_yaw: 180.0,
                limb_swing: 1.0,
                limb_swing_amount: 0.5,
                swing_progress: 0.0,
                fuse_flash: 0.0,
                hurt: false,
                death_time: 0.0,
                bed: None,
                meta: Default::default(),
                cape: Default::default(),
                name_tag: None,
                profile: None,
                uuid: None,
                held: None,
                armor: [None, None, None, None],
                spectator: false,
                object_data: 0,
                shadow: Default::default(),
                item: None,
                age: 0.0,
                frame_direction: 0,
                frame_rotation: 0,
                use_ticks: 0,
                fishing: false,
                riding: false,
                leash: None,
                beam: None,
                flight: None,
                squish: 0.0,
                squid: Default::default(),
                horse: None,
                mob: umicraft_game::entity::MobPose::None,
                ridden: false,
                block_lights: std::sync::Arc::default(),
                tied_to_hand: false,
                local: false,
                ghost_visible: false,
                flags: EntityFlags::default(),
            },
            // A dropped item has no entity mesh: P3 draws it from its item model.
            EntityRenderSnapshot {
                id: EntityId(4),
                kind: EntityKind::Item,
                light: umicraft_world::LightLevel::FULL_SKY,
                origin: glam::DVec3::ZERO,
                position: Vec3::new(16.0, 64.25, 10.0),
                yaw: 45.0,
                body_yaw: 45.0,
                pitch: 0.0,
                head_yaw: 45.0,
                limb_swing: 0.0,
                limb_swing_amount: 0.0,
                swing_progress: 0.0,
                fuse_flash: 0.0,
                hurt: false,
                death_time: 0.0,
                bed: None,
                meta: Default::default(),
                cape: Default::default(),
                name_tag: None,
                profile: None,
                uuid: None,
                held: None,
                armor: [None, None, None, None],
                spectator: false,
                object_data: 0,
                shadow: Default::default(),
                item: None,
                age: 0.0,
                frame_direction: 0,
                frame_rotation: 0,
                use_ticks: 0,
                fishing: false,
                riding: false,
                leash: None,
                beam: None,
                flight: None,
                squish: 0.0,
                squid: Default::default(),
                horse: None,
                mob: umicraft_game::entity::MobPose::None,
                ridden: false,
                block_lights: std::sync::Arc::default(),
                tied_to_hand: false,
                local: false,
                ghost_visible: false,
                flags: EntityFlags::default(),
            },
        ];

        let batches = mesh_entities(&snapshots);
        assert_eq!(batches[&TextureSlot::Steve].len(), 432);
        assert_eq!(batches[&TextureSlot::Zombie].len(), 432);
        assert_eq!(batches[&TextureSlot::Cow].len(), 324);
        assert_eq!(batches.len(), 3, "the dropped item adds no entity batch");
        assert!(!batches.contains_key(&TextureSlot::Alex));
    }
}

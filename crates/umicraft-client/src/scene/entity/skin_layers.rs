// SPDX-License-Identifier: MIT OR Apache-2.0

//! The 3D Skin Layers mod (ADR-0106): which outer parts are drawn as voxels,
//! the voxel meshes of the skins and where each one goes.
//!
//! The mesh of a skin is built once, the first time it is wanted, and only
//! moved afterwards: a frame transforms the cached vertices straight into the
//! batch of the skin.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat4, Vec3};
use umicraft_game::entity::EntityRenderSnapshot;
use umicraft_model::entity::{HumanoidModel, ModelPart, ModelVertex, SkinVoxels, TextureSlot};
use umicraft_render::EntityVertex;

use super::skins::SkinLookup;
use super::MatrixTransform;

/// The index of the head in [`HumanoidModel::parts`].
const HEAD: usize = 0;
/// The index of the body.
const BODY: usize = 1;
/// The index of the right arm.
const RIGHT_ARM: usize = 2;
/// The index of the left arm.
const LEFT_ARM: usize = 3;

/// The skin-part bit of each part (`EnumPlayerModelParts`).
const PART_BITS: [u8; 6] = [0x40, 0x02, 0x08, 0x04, 0x20, 0x10];
/// The armour slots (boots first) that cover each part.
const COVERED_BY: [&[usize]; 6] = [&[3], &[2, 1], &[2], &[2], &[1, 0], &[1, 0]];
/// How far a jacket may reach in depth under a cape, as the flat one does.
const CAPED_DEPTH: f32 = 1.125;
/// One model pixel in blocks.
const PIXEL: f32 = 1.0 / 16.0;

/// What the 3D Skin Layers mod asks for, read from it every frame
/// (`ModsRuntime::skin_layers`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinLayerSettings {
    /// The outer parts drawn as voxels, as skin-part bits.
    pub parts: u8,
    /// Whether the first-person arm has voxel sleeves.
    pub first_person_arm: bool,
    /// Whether player heads (worn, placed and as items) have a voxel hat.
    pub skulls: bool,
    /// Past this distance in blocks the flat layer is drawn.
    pub lod_distance: f32,
    /// How far the voxels of a head stand out, as a scale.
    pub head_size: f32,
    /// The same for the body and the limbs.
    pub body_size: f32,
    /// Whether the faces turned away from the camera are left out.
    pub fast: bool,
}

/// The pixels of the skins and the voxel meshes made from them.
#[derive(Default)]
pub(crate) struct VoxelCache {
    pixels: HashMap<TextureSlot, Vec<u8>>,
    /// By skin and arm width; `None` for a skin that has no voxel form.
    meshes: HashMap<(TextureSlot, bool), Option<Arc<SkinVoxels>>>,
}

impl VoxelCache {
    /// Records the pixels of the skin in `slot`, dropping the meshes of the
    /// skin that was there.
    pub(crate) fn insert(&mut self, slot: TextureSlot, rgba: Vec<u8>) {
        self.meshes.retain(|(cached, _), _| *cached != slot);
        self.pixels.insert(slot, rgba);
    }

    /// The voxels of the skin in `slot`, built on the first call.
    pub(crate) fn mesh(&mut self, slot: TextureSlot, is_slim: bool) -> Option<Arc<SkinVoxels>> {
        if let Some(mesh) = self.meshes.get(&(slot, is_slim)) {
            return mesh.clone();
        }
        // Nothing is remembered for a skin that has not arrived.
        let mesh = SkinVoxels::build(self.pixels.get(&slot)?, is_slim).map(Arc::new);
        self.meshes.insert((slot, is_slim), mesh.clone());
        mesh
    }
}

/// The voxel parts to draw for one model, each placed by its matrix.
#[derive(Clone)]
pub(crate) struct VoxelDraw {
    mesh: Arc<SkinVoxels>,
    /// From the voxels of a part (pixels from its pivot) to model space.
    parts: [Option<Mat4>; 6],
    fast: bool,
}

impl VoxelDraw {
    /// Appends every part to a batch of lit vertices, carried by `base` and
    /// seen from `eye` (in the space `base` leads to).
    pub(super) fn append(
        &self,
        base: &Mat4,
        eye: Option<Vec3>,
        light: u32,
        out: &mut Vec<EntityVertex>,
    ) {
        for index in 0..self.parts.len() {
            self.append_part(index, base, eye, light, out);
        }
    }

    fn append_part(
        &self,
        index: usize,
        base: &Mat4,
        eye: Option<Vec3>,
        light: u32,
        out: &mut Vec<EntityVertex>,
    ) {
        let Some(local) = self.parts[index] else {
            return;
        };
        let vertices = &self.mesh.parts[index].vertices;
        let matrix = *base * local;
        let xform = MatrixTransform::new(matrix);
        // In the space of the voxels, where the faces are axis aligned.
        let eye = eye
            .filter(|_| self.fast)
            .map(|eye| matrix.inverse().transform_point3(eye));
        out.reserve(vertices.len());
        for quad in vertices.chunks_exact(6) {
            if eye.is_some_and(|eye| faces_away(&quad[0], eye)) {
                continue;
            }
            // Four corners and one normal a quad: the other two are repeats.
            let a = xform.transform(quad[0], light);
            let corner = |vertex: &ModelVertex| EntityVertex {
                position: matrix
                    .transform_point3(Vec3::from(vertex.position))
                    .to_array(),
                uv: vertex.uv,
                ..a
            };
            let c = corner(&quad[2]);
            out.extend_from_slice(&[a, corner(&quad[1]), c, a, c, corner(&quad[5])]);
        }
    }

    /// Appends every part carried by `base` to a block-entity or item mesh,
    /// which is lit later.
    pub(crate) fn extend_model(&self, base: &Mat4, out: &mut Vec<ModelVertex>) {
        for (index, local) in self.parts.iter().enumerate() {
            let Some(local) = local else {
                continue;
            };
            let xform = MatrixTransform::new(*base * *local);
            out.extend(self.mesh.parts[index].vertices.iter().map(|&vertex| {
                let moved = xform.transform(vertex, 0);
                ModelVertex {
                    position: moved.position,
                    normal: moved.normal,
                    uv: moved.uv,
                }
            }));
        }
    }
}

/// Whether the quad of `vertex` shows its back to `eye`.
fn faces_away(vertex: &ModelVertex, eye: Vec3) -> bool {
    Vec3::from(vertex.normal).dot(eye - Vec3::from(vertex.position)) <= 0.0
}

/// The scale of a voxel part about the centre of its box.
fn about(center: [f32; 3], size: Vec3) -> Mat4 {
    let center = Vec3::from(center);
    Mat4::from_translation(center) * Mat4::from_scale(size) * Mat4::from_translation(-center)
}

/// Replaces the flat outer boxes of the posed `model` of a player by voxels,
/// where the mod, the skin parts, the armour and the distance to `camera`
/// allow it. The boxes taken over are removed from `model`.
pub(super) fn voxelize(
    ent: &EntityRenderSnapshot,
    model: &mut HumanoidModel,
    (slot, is_slim): (TextureSlot, bool),
    caped: bool,
    skins: &dyn SkinLookup,
    camera: Option<Vec3>,
) -> Option<VoxelDraw> {
    let settings = skins.skin_layers()?;
    if too_far(settings, ent.position, camera) {
        return None;
    }
    let mesh = skins.skin_voxels(slot, is_slim)?;
    let mut draw = VoxelDraw {
        mesh,
        parts: [None; 6],
        fast: settings.fast,
    };
    let root = Mat4::from_scale(Vec3::splat(PIXEL));
    for (index, part) in model.parts_mut().into_iter().enumerate() {
        // Armour is drawn over the flat layer; larger voxels would pierce it.
        let covered = COVERED_BY[index]
            .iter()
            .any(|&slot| ent.armor[slot].is_some());
        if part.boxes.len() < 2 || settings.parts & PART_BITS[index] == 0 || covered {
            continue;
        }
        let size = match index {
            HEAD => Vec3::splat(settings.head_size),
            BODY if caped => {
                let size = settings.body_size;
                Vec3::new(size, size, size.min(CAPED_DEPTH))
            }
            _ => Vec3::splat(settings.body_size),
        };
        draw.parts[index] = Some(part.transform(root) * about(draw.mesh.parts[index].center, size));
        part.boxes.truncate(1);
    }
    draw.parts.iter().any(Option::is_some).then_some(draw)
}

/// Whether `position` is past the distance at which the flat layer is drawn.
/// Without a camera (the inventory preview) nothing is too far.
pub(crate) fn too_far(settings: SkinLayerSettings, position: Vec3, camera: Option<Vec3>) -> bool {
    camera.is_some_and(|camera| position.distance(camera) > settings.lod_distance)
}

/// The voxel hat of a player head drawn from the skin in `slot`: `head` is the
/// skull model, whose hat box is removed, `root` carries its pixels to model
/// space and `place` is what the caller applies there.
pub(crate) fn voxel_hat(
    head: &mut ModelPart,
    (place, root): (Mat4, Mat4),
    slot: TextureSlot,
    skins: &dyn SkinLookup,
) -> Option<VoxelDraw> {
    let settings = skins.skin_layers().filter(|settings| settings.skulls)?;
    let mesh = skins.skin_voxels(slot, false)?;
    let mut parts = [None; 6];
    let size = Vec3::splat(settings.head_size);
    parts[HEAD] = Some(place * head.transform(root) * about(mesh.parts[HEAD].center, size));
    head.boxes.truncate(1);
    Some(VoxelDraw {
        mesh,
        parts,
        // A head is small: its far faces are not worth a test each.
        fast: false,
    })
}

/// The voxel sleeves of the first-person arms.
#[derive(Clone)]
pub(crate) struct ArmVoxels {
    /// Placed in the space of [`HumanoidModel::first_person_arm`].
    draw: VoxelDraw,
}

impl ArmVoxels {
    /// The sleeves the mod takes over for the hand drawn with `(skin, slim,
    /// skin parts)`, and the skin parts left to the flat model.
    pub(crate) fn new(
        (slot, is_slim, skin_parts): (TextureSlot, bool, u8),
        skins: &dyn SkinLookup,
    ) -> (Option<Self>, u8) {
        let Some(settings) = skins
            .skin_layers()
            .filter(|settings| settings.first_person_arm)
        else {
            return (None, skin_parts);
        };
        let Some(mesh) = skins.skin_voxels(slot, is_slim) else {
            return (None, skin_parts);
        };
        let mut draw = VoxelDraw {
            mesh,
            parts: [None; 6],
            fast: settings.fast,
        };
        let mut flat = skin_parts;
        for (index, left) in [(RIGHT_ARM, false), (LEFT_ARM, true)] {
            if skin_parts & settings.parts & PART_BITS[index] == 0 {
                continue;
            }
            let size = Vec3::splat(settings.body_size);
            draw.parts[index] = Some(
                HumanoidModel::first_person_arm_matrix(is_slim, left)
                    * about(draw.mesh.parts[index].center, size),
            );
            flat &= !PART_BITS[index];
        }
        (Some(Self { draw }), flat)
    }

    /// Appends the sleeve of one arm, carried into camera space by
    /// `to_camera`.
    pub(crate) fn append(
        &self,
        left: bool,
        to_camera: &Mat4,
        light: u32,
        out: &mut Vec<EntityVertex>,
    ) {
        let index = if left { LEFT_ARM } else { RIGHT_ARM };
        // The camera is the origin of its own space.
        self.draw
            .append_part(index, to_camera, Some(Vec3::ZERO), light, out);
    }
}

/// A lookup over one skin held in memory, which every player of the default
/// skins wears: for the tests, the benchmark and the screenshots.
pub struct MemorySkins {
    settings: Option<SkinLayerSettings>,
    cache: RefCell<VoxelCache>,
}

impl MemorySkins {
    /// The 64×64 `rgba` with the mod set to `settings` (`None` is off).
    #[must_use]
    pub fn new(settings: Option<SkinLayerSettings>, rgba: &[u8]) -> Self {
        let mut cache = VoxelCache::default();
        cache.insert(TextureSlot::Steve, rgba.to_vec());
        cache.insert(TextureSlot::Alex, rgba.to_vec());
        Self {
            settings,
            cache: cache.into(),
        }
    }
}

impl SkinLookup for MemorySkins {
    fn skin(&self, _url: &str) -> Option<u32> {
        None
    }

    fn cape(&self, _url: &str) -> Option<u32> {
        None
    }

    fn skin_layers(&self) -> Option<SkinLayerSettings> {
        self.settings
    }

    fn skin_voxels(&self, slot: TextureSlot, is_slim: bool) -> Option<Arc<SkinVoxels>> {
        self.cache.borrow_mut().mesh(slot, is_slim)
    }
}

#[cfg(test)]
mod tests {
    use umicraft_game::entity::{EntityFlags, EntityId, EntityItem, EntityKind};

    use super::super::mobs::build_entity_layers_for;
    use super::super::{mesh_entities, mesh_entities_with_skins, Viewer};
    use super::*;

    const ALL: u8 = 0x7F;
    /// The flat player: twelve boxes.
    const FLAT: usize = 12 * 36;

    fn settings() -> SkinLayerSettings {
        SkinLayerSettings {
            parts: ALL,
            first_person_arm: true,
            skulls: true,
            lod_distance: 12.0,
            head_size: 1.15,
            body_size: 1.15,
            fast: false,
        }
    }

    /// A skin whose every pixel is opaque.
    fn skin() -> Vec<u8> {
        vec![255; 64 * 64 * 4]
    }

    fn player(skin_parts: u8) -> EntityRenderSnapshot {
        let mut ent = EntityRenderSnapshot::new(EntityId(1), EntityKind::Player, Vec3::ZERO);
        ent.flags = EntityFlags::new(0, skin_parts);
        ent
    }

    /// The flat vertices and the voxel parts of the body of `ent`.
    fn body(
        ent: &EntityRenderSnapshot,
        skins: &MemorySkins,
        camera: Option<Vec3>,
    ) -> (usize, [bool; 6]) {
        let viewer = Viewer {
            camera,
            ..Viewer::default()
        };
        let layer = build_entity_layers_for(ent, skins, viewer).remove(0);
        let parts = layer
            .voxels
            .map_or([false; 6], |draw| draw.parts.map(|part| part.is_some()));
        (layer.vertices.len(), parts)
    }

    fn count(ent: &EntityRenderSnapshot, skins: &MemorySkins, camera: Vec3) -> usize {
        let mut voxels = HashMap::new();
        let flat = mesh_entities_with_skins(&mut voxels, std::slice::from_ref(ent), skins, camera);
        flat.values().chain(voxels.values()).map(Vec::len).sum()
    }

    #[test]
    fn with_the_mod_off_the_player_is_unchanged() {
        let off = MemorySkins::new(None, &skin());
        assert_eq!(body(&player(ALL), &off, None), (FLAT, [false; 6]));
        let plain = mesh_entities(&[player(ALL)]);
        let mut voxels = HashMap::new();
        let looked_up = mesh_entities_with_skins(&mut voxels, &[player(ALL)], &off, Vec3::ZERO);
        assert!(voxels.is_empty());
        let positions = |batches: &HashMap<TextureSlot, Vec<EntityVertex>>| {
            let mut all: Vec<_> = batches.values().flatten().map(|v| v.position).collect();
            all.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
            all
        };
        assert_eq!(positions(&plain), positions(&looked_up));
    }

    #[test]
    fn with_the_mod_on_every_outer_part_is_voxels() {
        let on = MemorySkins::new(Some(settings()), &skin());
        assert_eq!(body(&player(ALL), &on, None), (FLAT / 2, [true; 6]));
        assert!(count(&player(ALL), &on, Vec3::ZERO) > FLAT);
    }

    #[test]
    fn a_part_the_player_turned_off_has_no_voxels() {
        let on = MemorySkins::new(Some(settings()), &skin());
        for (index, bit) in PART_BITS.into_iter().enumerate() {
            let (flat, parts) = body(&player(ALL & !bit), &on, None);
            assert_eq!(flat, FLAT / 2);
            let expected: [bool; 6] = std::array::from_fn(|other| other != index);
            assert_eq!(parts, expected, "bit {bit:#x}");
        }
        assert_eq!(body(&player(0), &on, None), (FLAT / 2, [false; 6]));
    }

    #[test]
    fn a_part_the_mod_leaves_alone_stays_flat() {
        let mut only_hat = settings();
        only_hat.parts = PART_BITS[HEAD];
        let on = MemorySkins::new(Some(only_hat), &skin());
        let (flat, parts) = body(&player(ALL), &on, None);
        assert_eq!(flat, FLAT - 36);
        assert_eq!(parts, [true, false, false, false, false, false]);
    }

    #[test]
    fn past_the_distance_the_flat_layer_is_drawn() {
        let on = MemorySkins::new(Some(settings()), &skin());
        let near = Vec3::new(0.0, 0.0, 11.0);
        let far = Vec3::new(0.0, 0.0, 13.0);
        assert_eq!(body(&player(ALL), &on, Some(near)).1, [true; 6]);
        assert_eq!(body(&player(ALL), &on, Some(far)), (FLAT, [false; 6]));
        assert_eq!(count(&player(ALL), &on, far), FLAT);
    }

    #[test]
    fn armour_keeps_the_flat_layer_under_it() {
        let on = MemorySkins::new(Some(settings()), &skin());
        let mut ent = player(ALL);
        ent.armor[3] = Some(EntityItem {
            item_id: 306,
            damage: 0,
            count: 1,
            nbt: None,
        });
        let (_, parts) = body(&ent, &on, None);
        assert_eq!(parts, [false, true, true, true, true, true]);
    }

    #[test]
    fn the_fast_render_leaves_out_the_faces_turned_away() {
        let full = MemorySkins::new(Some(settings()), &skin());
        let mut fast_settings = settings();
        fast_settings.fast = true;
        let fast = MemorySkins::new(Some(fast_settings), &skin());
        let camera = Vec3::new(0.0, 1.0, 5.0);
        let (full, fast) = (
            count(&player(ALL), &full, camera),
            count(&player(ALL), &fast, camera),
        );
        assert!(fast < full * 3 / 4, "{fast} of {full}");
        assert!(fast > FLAT);
    }

    #[test]
    fn the_sleeve_of_the_first_person_arm_is_voxels() {
        let on = MemorySkins::new(Some(settings()), &skin());
        let (voxels, flat) = ArmVoxels::new((TextureSlot::Steve, false, ALL), &on);
        assert_eq!(flat, ALL & !(0x04 | 0x08));
        let mut out = Vec::new();
        voxels
            .expect("sleeves")
            .append(false, &Mat4::IDENTITY, 0, &mut out);
        // Around the flat arm: the voxels stand out of it on both sides.
        let extent = |positions: Vec<[f32; 3]>| {
            let xs = positions.iter().map(|p| p[0]);
            (
                xs.clone().fold(f32::MAX, f32::min),
                xs.fold(f32::MIN, f32::max),
            )
        };
        let sleeve = extent(out.iter().map(|v| v.position).collect());
        let bare = HumanoidModel::first_person_arm(false, 0);
        let bare = extent(bare.iter().map(|v| v.position).collect());
        assert!(
            sleeve.0 < bare.0 && sleeve.1 > bare.1,
            "{sleeve:?} {bare:?}"
        );
        assert!(sleeve.0 > bare.0 - 0.05 && sleeve.1 < bare.1 + 0.05);

        let off = MemorySkins::new(None, &skin());
        assert_eq!(
            ArmVoxels::new((TextureSlot::Steve, false, ALL), &off).1,
            ALL
        );
    }

    #[test]
    fn a_skin_is_meshed_once() {
        let mut cache = VoxelCache::default();
        assert!(cache.mesh(TextureSlot::Skin(0), false).is_none());
        cache.insert(TextureSlot::Skin(0), skin());
        let first = cache.mesh(TextureSlot::Skin(0), false).expect("voxels");
        let again = cache.mesh(TextureSlot::Skin(0), false).expect("voxels");
        assert!(Arc::ptr_eq(&first, &again));
        cache.insert(TextureSlot::Skin(0), skin());
        let fresh = cache.mesh(TextureSlot::Skin(0), false).expect("voxels");
        assert!(!Arc::ptr_eq(&first, &fresh), "new pixels, new mesh");
    }

    /// A player with a plain skin under a red hat and a blue jacket, both with
    /// holes, rendered with the mod off and on. Set `UMICRAFT_SKIN_DUMP` to a
    /// folder to keep the two pictures.
    #[test]
    #[ignore = "requires a GPU adapter"]
    fn the_voxel_hat_and_jacket_change_the_picture() {
        use umicraft_render::{Camera, Overlay, Renderer};

        let mut skin = umicraft_assets::skin::procedural_fallback_skin(Default::default());
        let mut checker = |x0: usize, y0: usize, x1: usize, y1: usize, rgb: [u8; 3]| {
            for y in y0..y1 {
                for x in x0..x1 {
                    let shade = if (x + y) % 2 == 0 { 0 } else { 40 };
                    if (x / 2 + y / 2) % 2 == 0 {
                        let [r, g, b] = rgb;
                        skin[(y * 64 + x) * 4..][..4].copy_from_slice(&[r - shade, g, b, 255]);
                    }
                }
            }
        };
        checker(32, 0, 64, 16, [230, 40, 40]);
        checker(16, 32, 40, 48, [90, 60, 220]);

        let (width, height) = (480, 480);
        let mut renderer = Renderer::new_offscreen(width, height).expect("offscreen renderer");
        let texture = renderer.create_entity_texture(&skin, 64, 64);
        let mut ent = player(ALL);
        ent.light = umicraft_world::LightLevel::FULL_SKY;
        ent.body_yaw = 35.0;
        ent.head_yaw = 35.0;
        ent.uuid = Some([0; 16]);
        // Stand the camera in front of the head; the vertices are relative to
        // its render origin.
        let camera = Camera::new(Vec3::new(0.0, 1.45, 2.0), 0.0, 0.0);
        ent.position = -camera.render_origin().as_vec3();
        let mut frame = |settings: Option<SkinLayerSettings>| {
            let skins = MemorySkins::new(settings, &skin);
            let mut voxels = HashMap::new();
            let flat = mesh_entities_with_skins(&mut voxels, &[ent.clone()], &skins, Vec3::ZERO);
            let batches: Vec<_> = [&flat, &voxels]
                .into_iter()
                .filter_map(|batches| batches.get(&TextureSlot::Steve))
                .map(|vertices| (vertices.as_slice(), texture.bind_group()))
                .collect();
            renderer.upload_entities(&batches);
            let mut camera = camera;
            camera.set_aspect(width, height);
            renderer
                .render(&camera, &Overlay::new(width, height))
                .expect("render");
            renderer.read_pixels().expect("pixels")
        };
        let off = frame(None);
        let on = frame(Some(settings()));
        let changed = off
            .rgba
            .chunks_exact(4)
            .zip(on.rgba.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 500, "{changed} pixels");
        if let Ok(folder) = std::env::var("UMICRAFT_SKIN_DUMP") {
            for (name, image) in [("off", &off), ("on", &on)] {
                let path = format!("{folder}/skin_layers_3d_{name}.png");
                let file = std::fs::File::create(path).expect("dump file");
                let mut encoder = png::Encoder::new(file, image.width, image.height);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .and_then(|mut writer| writer.write_image_data(&image.rgba))
                    .expect("png");
            }
        }
    }
}

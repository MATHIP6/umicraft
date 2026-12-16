// SPDX-License-Identifier: MIT OR Apache-2.0

//! Entity texture registry: the jar paths, the procedural fallbacks and the
//! GPU textures keyed by [`TextureSlot`].
//!
//! The table lives in `specs`; horse coats are composed on first use.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use crate::resources::game_files::GameFiles;
use crate::scene::block_entity::BannerDesign;
use crate::scene::block_entity::{BannerDesigns, BlockEntityMeshes};
use glam::{Mat4, Vec3};
use umicraft_game::entity::EntityRenderSnapshot;
use umicraft_game::hand::HandPose;
use umicraft_mesh::item::ItemMesh;
use umicraft_model::entity::{BipedStyle, SkinVoxels, TextureSlot};
use umicraft_render::{EntityTexture, EntityVertex, Renderer};
use umicraft_ui::FontAtlas;

use super::armor::armor_texture;
use super::banner_cache::BannerCache;
use super::capes::{CapeSet, CapeSettings};
use super::custom_models::{CemImage, CustomModels};
use super::fire::{FireStrip, FireStrips};
use super::hand::skinned_hand_vertices;
use super::horse_coat::horse_coat;
use super::mesh_entities_with;
use super::mobs::skin_slot;
use super::player::has_slim_arms;
use super::random_entities::{RandomEntities, RandomImage};
use super::skin_layers::{ArmVoxels, SkinLayerSettings, VoxelCache};
use super::skins::{SkinKind, SkinLookup, SkinSet};
use super::specs::{texture_specs, TextureSpec};
use crate::scene::map::{map_arm_vertices, MapBatch, ARM_LIGHT};

/// Loads the picture at `path` from the packs or the jar, or falls back to
/// the procedural one.
pub fn load_or_fallback<F>(files: &GameFiles, path: &str, fallback_fn: F) -> (Vec<u8>, u32, u32)
where
    F: FnOnce() -> (Vec<u8>, u32, u32),
{
    files.read_png(path).unwrap_or_else(fallback_fn)
}

/// Procedural dirt texture (16×16) used as a clean-room fallback for dropped blocks.
#[must_use]
pub fn procedural_dirt_texture() -> Vec<u8> {
    let mut rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let idx = (y * 16 + x) * 4;
            let hash = ((x * 37 + y * 17) ^ ((x << 3) + y)) % 256;
            let shade = (hash % 30) as u8 + 110;
            rgba[idx] = (f32::from(shade) * 0.65) as u8;
            rgba[idx + 1] = (f32::from(shade) * 0.45) as u8;
            rgba[idx + 2] = (f32::from(shade) * 0.28) as u8;
            rgba[idx + 3] = 255;
        }
    }
    rgba
}

/// Whether the sign text texture made from `current` must be remade for
/// `wanted`.
fn needs_sign_font(current: Option<&Arc<FontAtlas>>, wanted: &Arc<FontAtlas>) -> bool {
    current.is_none_or(|current| !Arc::ptr_eq(current, wanted))
}

// ---------------------------------------------------------------------------
// Texture registry
// ---------------------------------------------------------------------------

/// GPU texture registry keyed by [`TextureSlot`].
///
/// Adding a new mob = add one entry in [`texture_specs`].
pub struct EntityTextures {
    /// The textures of the table, and the horse coats seen so far.
    textures: RefCell<HashMap<TextureSlot, EntityTexture>>,
    /// The packs and the jar the coats, armour and banners are composed from.
    files: GameFiles,
    /// The skins and capes of players.
    skins: RefCell<SkinSet>,
    /// The third-party capes of players (ADR-0081).
    capes: RefCell<CapeSet>,
    /// What the 3D Skin Layers mod asks for, `None` while it is off.
    skin_layers: Cell<Option<SkinLayerSettings>>,
    /// The skin pixels and the voxel meshes of the 3D Skin Layers (ADR-0106).
    voxels: RefCell<VoxelCache>,
    /// The voxel vertices of the last frame, kept for their buffers.
    // shortcut: a slot keeps the capacity of its largest frame until the textures
    // are reloaded; trim it if memory with many skins matters.
    voxel_batches: RefCell<HashMap<TextureSlot, Vec<EntityVertex>>>,
    /// The custom entity models of the packs (ADR-0089).
    custom_models: CustomModels,
    /// The alternative mob textures of the packs (ADR-0089).
    random_entities: RandomEntities,
    /// How the flames on a burning entity play the fire strips of the packs.
    fire_strips: FireStrips,
    /// The composed banner designs among `textures`.
    banners: RefCell<BannerCache>,
    /// The font atlas the sign text texture was made from: the glyph UVs of
    /// the sign renderer are only right for this atlas.
    sign_font: RefCell<Option<Arc<FontAtlas>>>,
    /// The camera yaw the flames of burning entities face.
    view_yaw: Cell<f32>,
    /// The camera pitch the experience orbs face.
    view_pitch: Cell<f32>,
    /// Whether the local player is a spectator, who sees invisible entities.
    viewer_is_spectator: Cell<bool>,
    /// The pose of the players, 1.8 or 1.7 (ADR-0079).
    biped_style: Cell<BipedStyle>,
    /// Whether the shadows under the entities are drawn ("Entity Shadows").
    shadows_enabled: Cell<bool>,
    /// Where the camera is, for the distance at which a shadow fades.
    camera: Cell<glam::Vec3>,
    /// The swing progress of the first-person arm, which the line of the
    /// local player's bobber follows.
    hand_swing: Cell<f32>,
    /// How far through its 30 ticks the elder guardian that haunts the screen
    /// is, `None` when it does not.
    appearance: Cell<Option<f32>>,
    /// What the player sees, to leave out the entities that are not in view.
    cull_view: Cell<Option<super::cull::CullView>>,
    /// The chests of the frame, meshed by the block-entity renderer and drawn
    /// with the entities (P7c). Taken by the next upload.
    block_entities: RefCell<BlockEntityMeshes>,
    /// The entities the mods marked for the mask of their post passes (API 1.4).
    marks: RefCell<super::EntityMarks>,
    /// How the mods want the entities drawn (API 1.7).
    looks: RefCell<umicraft_modhost::LookTable>,
}

/// One registry picture, read and decoded but not yet on the GPU.
struct DecodedSpec {
    slot: TextureSlot,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    /// The fire sprite index and its animation strip, for the fire slots.
    fire_strip: Option<(usize, FireStrip)>,
}

/// Every entity picture of a set of game files, decoded and waiting for
/// [`EntityTextures::from_images`].
///
/// Decoding the ~150 PNGs is most of the cost of the entity textures and needs
/// no renderer, so the start-up does it on a worker thread and the window only
/// uploads (docs/perf-log.md, 2026-11-28).
pub struct EntityImages {
    files: GameFiles,
    specs: Vec<DecodedSpec>,
    custom_models: CustomModels,
    custom_images: Vec<CemImage>,
    random_entities: RandomEntities,
    random_images: Vec<RandomImage>,
}

impl EntityImages {
    /// Reads and decodes the pictures of `files` (packs, then the jar), with
    /// the procedural fallback for a missing one. The registry is split over
    /// the available cores.
    #[must_use]
    pub fn decode(files: GameFiles) -> Self {
        let specs = decode_specs(&files);
        let (custom_models, custom_images) = CustomModels::load(&files);
        let (random_entities, random_images) = RandomEntities::load(&files);
        Self {
            files,
            specs,
            custom_models,
            custom_images,
            random_entities,
            random_images,
        }
    }
}

/// The threads that decode the registry. Using every core starved the render
/// thread, which was applying the title screen's assets at the same time.
const DECODE_THREADS: usize = 4;

/// Decodes the whole registry, one slice of it per thread; the order of the
/// registry is kept.
fn decode_specs(files: &GameFiles) -> Vec<DecodedSpec> {
    let specs = texture_specs();
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(DECODE_THREADS);
    let slice = specs.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let workers: Vec<_> = specs
            .chunks(slice)
            .map(|part| {
                scope.spawn(move || {
                    part.iter()
                        .map(|spec| decode_spec(files, spec))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    })
}

/// Decodes one registry picture and, for a fire slot, reads its animation.
fn decode_spec(files: &GameFiles, spec: &TextureSpec) -> DecodedSpec {
    let (rgba, width, height) = load_or_fallback(files, spec.jar_path, spec.fallback);
    let fire_strip = match spec.slot {
        TextureSlot::Fire(sprite) => {
            let mcmeta = files.read(&format!("{}.mcmeta", spec.jar_path));
            Some((
                usize::from(sprite),
                FireStrip::new(width, height, mcmeta.as_deref()),
            ))
        }
        _ => None,
    };
    DecodedSpec {
        slot: spec.slot,
        rgba,
        width,
        height,
        fire_strip,
    }
}

impl EntityTextures {
    /// Loads all entity textures from the verified jar or procedural
    /// fallbacks, without resource packs (demos and tests).
    #[must_use]
    pub fn load(renderer: &Renderer) -> Self {
        Self::from_files(renderer, GameFiles::jar_only())
    }

    /// Loads all entity textures from `files` (packs, then the jar) or
    /// procedural fallbacks.
    #[must_use]
    pub fn from_files(renderer: &Renderer, files: GameFiles) -> Self {
        Self::from_images(renderer, EntityImages::decode(files))
    }

    /// Uploads `images`, decoded earlier by [`EntityImages::decode`], to the
    /// GPU. This is the part that must run on the render thread.
    #[must_use]
    pub fn from_images(renderer: &Renderer, images: EntityImages) -> Self {
        let EntityImages {
            files,
            specs,
            custom_models,
            custom_images,
            random_entities,
            random_images,
        } = images;
        let mut textures = HashMap::new();
        let mut fire_strips = FireStrips::default();
        let mut voxels = VoxelCache::default();
        for spec in specs {
            if matches!(spec.slot, TextureSlot::Steve | TextureSlot::Alex) {
                voxels.insert(spec.slot, spec.rgba.clone());
            }
            if let Some((sprite, strip)) = spec.fire_strip {
                if let Some(slot) = fire_strips.0.get_mut(sprite) {
                    *slot = strip;
                }
            }
            // The glowing layers and the guardian beam scroll their
            // coordinates past the edge.
            let texture = if spec.slot.repeats() {
                renderer.create_repeating_entity_texture(&spec.rgba, spec.width, spec.height)
            } else {
                renderer.create_entity_texture(&spec.rgba, spec.width, spec.height)
            };
            textures.insert(spec.slot, texture);
        }
        for image in custom_images {
            let texture = renderer.create_entity_texture(&image.rgba, image.width, image.height);
            textures.insert(image.slot, texture);
        }
        for image in random_images {
            let texture = if image.repeats {
                renderer.create_repeating_entity_texture(&image.rgba, image.width, image.height)
            } else {
                renderer.create_entity_texture(&image.rgba, image.width, image.height)
            };
            textures.insert(image.slot, texture);
        }
        Self {
            textures: RefCell::new(textures),
            custom_models,
            random_entities,
            fire_strips,
            files,
            skins: RefCell::new(SkinSet::new()),
            capes: RefCell::new(CapeSet::new()),
            skin_layers: Cell::new(None),
            voxels: RefCell::new(voxels),
            voxel_batches: RefCell::default(),
            banners: RefCell::default(),
            sign_font: RefCell::new(None),
            cull_view: Cell::new(None),
            view_yaw: Cell::new(0.0),
            view_pitch: Cell::new(0.0),
            viewer_is_spectator: Cell::new(false),
            biped_style: Cell::new(BipedStyle::V1_8),
            shadows_enabled: Cell::new(true),
            camera: Cell::new(glam::Vec3::ZERO),
            hand_swing: Cell::new(0.0),
            marks: RefCell::default(),
            looks: RefCell::default(),
            appearance: Cell::new(None),
            block_entities: RefCell::default(),
        }
    }

    /// Remakes the sign text texture when `font` is not the atlas it was made
    /// from. The UI font is swapped after the textures are loaded (a theme
    /// with an HD font, a GUI scale change), and glyph UVs of the new atlas
    /// read garbage from a texture of the old one; calling this with the
    /// atlas the sign renderer lays the text out with keeps the two in step.
    /// The check is a pointer comparison, so a steady frame does nothing.
    pub fn sync_sign_font(&self, renderer: &Renderer, font: &Arc<FontAtlas>) {
        if !needs_sign_font(self.sign_font.borrow().as_ref(), font) {
            return;
        }
        self.set_sign_font(renderer, font);
        *self.sign_font.borrow_mut() = Some(Arc::clone(font));
    }

    /// Makes the texture of the sign text from the coverage of `font`: white
    /// with the coverage as alpha, so the entity pass's alpha test cuts the
    /// glyphs out and the chat colour of each vertex tints them (black, the
    /// colour `0` of the reference, unless the line says otherwise). The
    /// glyph UVs of the sign renderer address this atlas; see
    /// [`Self::sync_sign_font`].
    fn set_sign_font(&self, renderer: &Renderer, font: &FontAtlas) {
        let rgba: Vec<u8> = font
            .pixels
            .iter()
            .flat_map(|&coverage| [255, 255, 255, coverage])
            .collect();
        let texture = renderer.create_entity_texture(&rgba, font.width, font.height);
        self.textures
            .borrow_mut()
            .insert(TextureSlot::SignText, texture);
    }

    /// Sets the camera yaw (radians, `umicraft_render::Camera` convention)
    /// that the flames of burning entities face.
    pub fn set_view_yaw(&self, yaw: f32) {
        self.view_yaw.set(yaw);
    }

    /// Sets the camera pitch (radians, `umicraft_render::Camera` convention)
    /// that the experience orbs face.
    pub fn set_view_pitch(&self, pitch: f32) {
        self.view_pitch.set(pitch);
    }

    /// Sets the entities the mods marked this frame (API 1.4); the next
    /// [`mesh_and_upload`](Self::mesh_and_upload) draws them into the mask.
    pub fn set_marks(&self, highlights: &[umicraft_modhost::Highlight]) {
        self.marks.borrow_mut().set(highlights);
    }

    /// Replaces the entity looks of the mods (API 1.7, ADR-0110); called when the
    /// host rebuilt its table.
    pub fn set_looks(&self, looks: &umicraft_modhost::LookTable) {
        self.looks.borrow_mut().clone_from(looks);
    }

    /// Sets where the player is and looks (the space of the entity snapshots), to
    /// leave out the entities that are out of view.
    pub fn set_cull_view(&self, eye: glam::Vec3, forward: glam::Vec3) {
        self.cull_view
            .set(Some(super::cull::CullView { eye, forward }));
    }

    /// Sets the position of the camera, which decides how far a shadow is
    /// still drawn.
    pub fn set_camera_position(&self, position: glam::Vec3) {
        self.camera.set(position);
    }

    /// Sets the swing progress of the first-person arm (`HandPose::swing`),
    /// where the line of the local player's bobber ties in first person.
    pub fn set_hand_swing(&self, swing: f32) {
        self.hand_swing.set(swing);
    }

    /// Sets how far through its life the elder guardian that haunts the screen
    /// is (`0..=1`, MCP `MobAppearance`), or `None` for none.
    pub fn set_mob_appearance(&self, progress: Option<f32>) {
        self.appearance.set(progress);
    }

    /// Hands over the tile-entity vertices of this frame, which the next
    /// upload draws with the entities.
    pub(crate) fn set_block_entities(&self, meshes: BlockEntityMeshes) {
        *self.block_entities.borrow_mut() = meshes;
    }

    /// Switches the custom entity models of resource packs ("Custom Entity
    /// Models"); on by default in the options, off until this is called.
    pub fn set_custom_models_enabled(&self, enabled: bool) {
        self.custom_models.set_enabled(enabled);
    }

    /// Switches the shadows under the entities (`GameSettings` "Entity
    /// Shadows"); on by default.
    pub fn set_shadows_enabled(&self, enabled: bool) {
        self.shadows_enabled.set(enabled);
    }

    /// Tells whether the local player is a spectator, who sees the invisible
    /// entities as ghosts (MCP `isInvisibleToPlayer`).
    pub fn set_viewer_spectator(&self, spectator: bool) {
        self.viewer_is_spectator.set(spectator);
    }

    /// Sets the pose the players are drawn in: the 1.7 one while the
    /// 1.7 Animations mod asks for it (ADR-0079).
    pub fn set_biped_style(&self, style: BipedStyle) {
        self.biped_style.set(style);
    }

    /// Sets what the Capes mod asks for (`None` while it is off) and the
    /// UUID of the local player, whose cape comes from the chosen provider
    /// only (ADR-0081). Called every frame; a change starts the lookups over.
    pub fn set_capes(&self, settings: Option<CapeSettings>, own_uuid: Option<u128>) {
        self.capes.borrow_mut().configure(settings, own_uuid);
    }

    /// Sets what the 3D Skin Layers mod asks for (`None` while it is off)
    /// (ADR-0106).
    pub fn set_skin_layers(&self, settings: Option<SkinLayerSettings>) {
        self.skin_layers.set(settings);
    }

    /// What [`Self::set_skin_layers`] was last given: the GUI icons of player
    /// heads are redrawn when it changes.
    pub(crate) fn skin_layer_settings(&self) -> Option<SkinLayerSettings> {
        self.skin_layers.get()
    }

    /// Turns the skins, capes and third-party capes that finished
    /// downloading into GPU textures.
    fn collect_downloads(&self, renderer: &Renderer) {
        let mut textures = self.textures.borrow_mut();
        self.skins
            .borrow_mut()
            .collect(renderer, &mut textures, &mut self.voxels.borrow_mut());
        let mut uploaded = Vec::new();
        let mut stale = false;
        self.capes.borrow_mut().collect(
            |slot, rgba, width, height| {
                uploaded.push((slot, renderer.create_entity_texture(rgba, width, height)));
            },
            || stale = true,
        );
        if stale {
            textures.retain(|slot, _| !matches!(slot, TextureSlot::CustomCape(_)));
        }
        textures.extend(uploaded);
    }

    /// The texture and arm model of the first-person hand: those of the local
    /// player's body (the downloaded skin and its slim flag), or the default
    /// skin until the local profile is known.
    #[must_use]
    pub fn hand_skin(&self, local: Option<&EntityRenderSnapshot>) -> HandSkin {
        match local {
            Some(body) => {
                let is_slim = has_slim_arms(body);
                (
                    skin_slot(body, is_slim, self),
                    is_slim,
                    body.flags.skin_parts,
                )
            }
            None => (TextureSlot::Steve, false, ALL_SKIN_PARTS),
        }
    }

    /// Uploads the first-person hand, or hides it when `pose` shows no arm.
    pub fn upload_hand(&self, pose: &HandPose, bob: Mat4, skin: HandSkin, renderer: &mut Renderer) {
        let vertices = skinned_hand_vertices(pose, bob, skin, self);
        let textures = self.textures.borrow();
        match (vertices.is_empty(), textures.get(&skin.0)) {
            (false, Some(skin)) => renderer.set_hand(&vertices, skin.bind_group()),
            _ => renderer.clear_hand(),
        }
    }

    /// Composes the texture of `design` if it is missing (a banner icon in
    /// the GUI, which the tile-entity meshes of the frame do not cover).
    pub(crate) fn ensure_banner(&self, design: &BannerDesign, renderer: &Renderer) {
        let designs = BannerDesigns::from([(design.slot(), design.clone())]);
        self.banners.borrow_mut().ensure(
            &designs,
            &mut self.textures.borrow_mut(),
            &self.files,
            renderer,
        );
    }

    /// The bind group of the texture in `slot`, once it exists.
    pub(crate) fn bind_group_of(&self, slot: TextureSlot) -> Option<wgpu::BindGroup> {
        self.textures
            .borrow()
            .get(&slot)
            .map(|texture| texture.bind_group().clone())
    }

    /// Uploads the hand with an item drawn by a tile-entity model (a skull or
    /// a banner): the arm, if the pose shows it, then the item with its own
    /// texture. The hand is cleared when that texture is not ready.
    pub fn upload_hand_item(
        &self,
        pose: &HandPose,
        bob: Mat4,
        skin: HandSkin,
        item: (TextureSlot, &[EntityVertex]),
        renderer: &mut Renderer,
    ) {
        let arm = skinned_hand_vertices(pose, bob, skin, self);
        let textures = self.textures.borrow();
        let (Some(skin), Some(texture)) = (textures.get(&skin.0), textures.get(&item.0)) else {
            return renderer.clear_hand();
        };
        renderer.set_hand_batches(&[
            (arm.as_slice(), skin.bind_group()),
            (item.1, texture.bind_group()),
        ]);
    }

    /// Uploads the hands that hold a map: both arms, then the `map` batches.
    pub fn upload_hand_map(
        &self,
        pose: &HandPose,
        bob: Mat4,
        skin: HandSkin,
        map: &[MapBatch],
        renderer: &mut Renderer,
    ) {
        let (sleeves, flat) = ArmVoxels::new(skin, self);
        let mut arms = map_arm_vertices(pose, bob, (skin.1, flat));
        if let Some(sleeves) = sleeves {
            for (left, matrix) in [false, true].into_iter().zip(pose.map_arm_matrices()) {
                sleeves.append(left, &(bob * matrix), ARM_LIGHT, &mut arms);
            }
        }
        let textures = self.textures.borrow();
        let Some(skin) = textures.get(&skin.0) else {
            return renderer.clear_hand();
        };
        let mut batches = vec![(arms.as_slice(), skin.bind_group())];
        batches.extend(map.iter().map(|b| (b.vertices.as_slice(), &b.bind_group)));
        renderer.set_hand_batches(&batches);
    }

    /// Meshes all visible entities and uploads them to the GPU renderer.
    pub fn mesh_and_upload(&self, snapshots: &[EntityRenderSnapshot], renderer: &mut Renderer) {
        self.mesh_and_upload_with(snapshots, &[], renderer);
    }

    /// [`Self::mesh_and_upload`] with extra batches, such as framed maps.
    pub fn mesh_and_upload_with(
        &self,
        snapshots: &[EntityRenderSnapshot],
        extra: &[MapBatch],
        renderer: &mut Renderer,
    ) {
        umicraft_core::profile_scope!("mesh_entities");
        self.collect_downloads(renderer);
        let eye = super::Eye {
            position: self.camera.get(),
            yaw: self.view_yaw.get(),
            pitch: self.view_pitch.get(),
            hand_swing: self.hand_swing.get(),
        };
        self.random_entities.observe(snapshots, |_, _| None);
        let mut voxel_batches = self.voxel_batches.borrow_mut();
        let mut meshed = mesh_entities_with(
            &mut voxel_batches,
            snapshots,
            self,
            eye,
            super::Viewer {
                spectator: self.viewer_is_spectator.get(),
                style: self.biped_style.get(),
                camera: Some(self.camera.get()),
            },
            self.cull_view.get(),
            (&self.marks.borrow(), &self.looks.borrow()),
        );
        let apparition = self.appearance.get().map(|progress| {
            super::appearance::elder_guardian(
                self,
                self.camera.get(),
                (self.view_yaw.get(), self.view_pitch.get()),
                progress,
            )
        });
        merge_block_entities(&mut meshed, self.block_entities.take());
        self.compose_missing_coats(meshed.solid.keys(), renderer);
        let textures = self.textures.borrow();
        let mut solid = bound_batches(&meshed.solid, &textures);
        solid.extend(bound_batches(&voxel_batches, &textures));
        solid.extend(extra.iter().map(|b| (b.vertices.as_slice(), &b.bind_group)));
        renderer.upload_entities(&solid);
        let additive = bound_batches(&meshed.additive, &textures);
        renderer.upload_additive_entities(&additive);
        let glint = bound_batches(&meshed.glint, &textures);
        renderer.upload_glint_entities(&glint);
        let ghost = bound_batches(&meshed.ghost, &textures);
        renderer.upload_ghost_entities(&ghost);
        renderer.upload_tinted_entities(&bound_batches(&meshed.tinted, &textures));
        let apparition = apparition
            .as_ref()
            .map_or_else(Vec::new, |meshes| bound_batches(meshes, &textures));
        renderer.upload_apparition_entities(&apparition);
        if !self.shadows_enabled.get() {
            meshed.shadows.clear();
        }
        let shadows = bound_batches(&meshed.shadows, &textures);
        renderer.upload_shadow_entities(&shadows);
        let [tested, through] = &meshed.mask;
        renderer.upload_mask_entities(
            &bound_batches(tested, &textures),
            &bound_batches(through, &textures),
            meshed.marked,
        );
    }

    /// The face of the skin at `url` for a tab list head, once it is downloaded,
    /// with the hat layer when `hat` is set; the first call starts the download.
    pub(crate) fn face(&self, url: &str, hat: bool) -> Option<std::sync::Arc<[u8]>> {
        self.skins.borrow_mut().face(url, hat)
    }

    /// Draws `body` into the portrait of the icon atlas, `placement` carrying
    /// the model at the world origin into the icon box (`GuiInventory`'s
    /// player model). Only the lit layers are drawn: no shadow, no glint. `held`
    /// is the item geometry of the body (the item in the hand, a helmet block),
    /// already carried by `placement`.
    pub(crate) fn render_portrait(
        &self,
        body: &EntityRenderSnapshot,
        placement: Mat4,
        held: &ItemMesh,
        renderer: &mut Renderer,
    ) {
        self.collect_downloads(renderer);
        let mut voxel_batches = HashMap::new();
        let meshed = mesh_entities_with(
            &mut voxel_batches,
            std::slice::from_ref(body),
            self,
            super::Eye::default(),
            super::Viewer {
                style: self.biped_style.get(),
                ..super::Viewer::default()
            },
            None,
            (
                &super::EntityMarks::default(),
                &umicraft_modhost::LookTable::default(),
            ),
        );
        self.compose_missing_coats(meshed.solid.keys(), renderer);
        let textures = self.textures.borrow();
        let mut posed: Vec<(TextureSlot, Vec<EntityVertex>)> = meshed
            .solid
            .into_iter()
            .chain(voxel_batches)
            .filter(|(_, vertices)| !vertices.is_empty())
            .collect();
        for vertex in posed.iter_mut().flat_map(|(_, vertices)| vertices) {
            vertex.position = placement
                .transform_point3(Vec3::from(vertex.position))
                .to_array();
            vertex.normal = placement
                .transform_vector3(Vec3::from(vertex.normal))
                .normalize_or_zero()
                .to_array();
        }
        let batches: Vec<_> = posed
            .iter()
            .filter_map(|(slot, vertices)| {
                textures
                    .get(slot)
                    .map(|texture| (vertices.as_slice(), texture.bind_group()))
            })
            .collect();
        renderer.render_portrait(&batches, held);
    }

    /// Draws the enchanting screen's book into the portrait of the icon atlas;
    /// `vertices` are already in the icon box
    /// ([`crate::screens::enchant_book::book_vertices`]).
    pub(crate) fn render_book(&self, vertices: &[EntityVertex], renderer: &mut Renderer) {
        let textures = self.textures.borrow();
        if let Some(texture) = textures.get(&TextureSlot::EnchantingBook) {
            renderer.render_portrait(&[(vertices, texture.bind_group())], &ItemMesh::default());
        }
    }

    /// Creates the texture of every horse coat in `slots` that is not there yet.
    fn compose_missing_coats<'a>(
        &self,
        slots: impl Iterator<Item = &'a TextureSlot>,
        renderer: &Renderer,
    ) {
        for slot in slots {
            if self.textures.borrow().contains_key(slot) {
                continue;
            }
            let (rgba, w, h) = match *slot {
                TextureSlot::HorseCoat(variant) => horse_coat(&self.files, variant),
                // A missing armour texture leaves the piece undrawn.
                TextureSlot::Armor { .. }
                | TextureSlot::LeatherArmor { .. }
                | TextureSlot::LeatherOverlay { .. } => {
                    armor_texture(&self.files, *slot).unwrap_or((vec![0; 64 * 32 * 4], 64, 32))
                }
                _ => continue,
            };
            let texture = renderer.create_entity_texture(&rgba, w, h);
            self.textures.borrow_mut().insert(*slot, texture);
        }
    }
}

/// The batches of `meshes` that have vertices, each with the bind group of
/// its texture; a slot whose texture is not loaded is left out.
fn bound_batches<'a>(
    meshes: &'a HashMap<TextureSlot, Vec<EntityVertex>>,
    textures: &'a HashMap<TextureSlot, EntityTexture>,
) -> Vec<(&'a [EntityVertex], &'a wgpu::BindGroup)> {
    meshes
        .iter()
        .filter(|(_, verts)| !verts.is_empty())
        .filter_map(|(slot, verts)| {
            textures
                .get(slot)
                .map(|tex| (verts.as_slice(), tex.bind_group()))
        })
        .collect()
}

/// The texture of the first-person arm, whether its model is slim and the
/// skin layers the player shows (`EnumPlayerModelParts`).
pub type HandSkin = (TextureSlot, bool, u8);

/// Every skin layer on, as before the local profile is known.
const ALL_SKIN_PARTS: u8 = 0x7F;

/// Adds the tile entities of the frame to the entity meshes: the lit ones
/// (chests, signs, skulls, ...) to the solid pass, the beacon beam and the end
/// portal surface to the additive pass.
fn merge_block_entities(meshed: &mut super::MeshedEntities, block_entities: BlockEntityMeshes) {
    for (slot, vertices) in block_entities.solid {
        meshed.solid.entry(slot).or_default().extend(vertices);
    }
    for (slot, vertices) in block_entities.additive {
        meshed.additive.entry(slot).or_default().extend(vertices);
    }
}

impl SkinLookup for EntityTextures {
    fn skin(&self, url: &str) -> Option<u32> {
        self.skins.borrow_mut().lookup(url, SkinKind::Skin)
    }

    fn cape(&self, url: &str) -> Option<u32> {
        self.skins.borrow_mut().lookup(url, SkinKind::Cape)
    }

    fn custom_cape(&self, uuid: u128, name: &str) -> Option<u32> {
        self.capes.borrow_mut().lookup(uuid, name)
    }

    fn skin_layers(&self) -> Option<SkinLayerSettings> {
        self.skin_layers.get()
    }

    fn skin_voxels(&self, slot: TextureSlot, is_slim: bool) -> Option<Arc<SkinVoxels>> {
        self.voxels.borrow_mut().mesh(slot, is_slim)
    }

    fn custom_models(&self) -> Option<&CustomModels> {
        Some(&self.custom_models)
    }

    fn random_entities(&self) -> Option<&RandomEntities> {
        Some(&self.random_entities)
    }

    fn fire_strips(&self) -> Option<&FireStrips> {
        Some(&self.fire_strips)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_font_is_remade_only_for_another_atlas() {
        let first = Arc::new(FontAtlas::fallback());
        let same_pixels = Arc::new(FontAtlas::fallback());
        assert!(needs_sign_font(None, &first), "nothing made yet");
        assert!(!needs_sign_font(Some(&first), &Arc::clone(&first)));
        // A swapped UI font is a new atlas, even with the same content.
        assert!(needs_sign_font(Some(&first), &same_pixels));
    }

    #[test]
    fn the_end_portal_and_beacon_beam_reach_the_additive_pass() {
        // Regression: the additive batches of the tile entities were dropped,
        // so the end portal surface and the beacon beam were never drawn.
        let vertex = EntityVertex {
            position: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0; 2],
            light: 0,
        };
        let mut block_entities = BlockEntityMeshes::default();
        block_entities
            .additive
            .insert(TextureSlot::EndPortal, vec![vertex; 4]);
        block_entities
            .solid
            .insert(TextureSlot::EndPortal, vec![vertex; 2]);
        let mut meshed = super::super::MeshedEntities::default();
        merge_block_entities(&mut meshed, block_entities);
        assert_eq!(meshed.additive[&TextureSlot::EndPortal].len(), 4);
        assert_eq!(meshed.solid[&TextureSlot::EndPortal].len(), 2);
    }

    #[test]
    fn decoding_over_threads_keeps_the_registry_order_and_size() {
        // Without packs or a jar every picture is its procedural fallback, so
        // this needs no assets and no renderer.
        let decoded = decode_specs(&GameFiles::default());
        let expected: Vec<_> = texture_specs().iter().map(|spec| spec.slot).collect();
        let slots: Vec<_> = decoded.iter().map(|spec| spec.slot).collect();
        assert_eq!(slots, expected);
        assert!(decoded
            .iter()
            .all(|spec| spec.rgba.len() == spec.width as usize * spec.height as usize * 4));
    }
}

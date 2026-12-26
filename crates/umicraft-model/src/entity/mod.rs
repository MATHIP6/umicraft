// SPDX-License-Identifier: MIT OR Apache-2.0

//! 1.8 Entity box models, mob models, and animation posing.
//!
//! Each mob lives in its own submodule. Shared geometry primitives
//! ([`ModelVertex`], [`ModelBox`], [`ModelPart`]) and the texture-slot
//! registry ([`TextureSlot`], [`MeshLayer`]) are defined here.

mod armor;
mod armor_stand;
mod banner;
mod bat;
mod blaze;
mod book;
mod cape;
mod cem;
mod cem_parts;
mod chest;
mod chicken;
pub mod child;
mod creeper;
mod dragon;
mod enderman;
mod endermite;
mod ghast;
mod guardian;
mod horse;
mod humanoid;
mod iron_golem;
mod ocelot;
mod pose;
mod quadruped;
mod rabbit;
mod sheep;
mod sign;
mod silverfish;
mod skin_voxels;
mod slime;
mod snowman;
mod spider;
mod squid;
mod villager;
mod wither;
mod wolf;

pub use armor::ArmorMaterial;
pub use armor_stand::{ArmorStandModel, ArmorStandPose, ARMOR_LEG_PIVOT_Y};
pub use banner::{banner_sway, BannerModel};
pub use bat::BatModel;
pub use blaze::BlazeModel;
pub use book::{BookModel, BookPose};
pub use cape::CapeModel;
pub use cem::CemRig;
pub use cem_parts::CemMob;
pub use chest::{chest_facing_degrees, ChestModel};
pub use chicken::ChickenModel;
pub use creeper::CreeperModel;
pub use dragon::{DragonModel, FlightFrame};
pub use enderman::EndermanModel;
pub use endermite::EndermiteModel;
pub use ghast::{GhastModel, RENDER_SCALE as GHAST_SCALE};
pub use guardian::{GuardianLook, GuardianModel};
pub use horse::{HorseLook, HorseModel};
pub use humanoid::HumanoidModel;
pub use iron_golem::{triangle_wave, GolemAction, IronGolemModel};
pub use ocelot::{OcelotModel, OcelotPose};
pub use pose::{ArmPose, BipedStyle, HumanoidPose};
pub use quadruped::QuadrupedModel;
pub use rabbit::RabbitModel;
pub use sheep::SheepModel;
pub use sign::{sign_text_transform, standing_sign_degrees, wall_sign_degrees, SignModel};
pub use silverfish::SilverfishModel;
pub use skin_voxels::{SkinVoxels, VoxelPart};
pub use slime::SlimeModel;
pub use snowman::SnowmanModel;
pub use spider::SpiderModel;
pub use squid::SquidModel;
pub use villager::{witch_nose_angles, VillagerModel};
pub use wither::WitherModel;
pub use wolf::WolfModel;

use glam::{Mat4, Vec3};

// ---------------------------------------------------------------------------
// Shared geometry primitives
// ---------------------------------------------------------------------------

/// A single vertex produced by an entity model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelVertex {
    /// Local vertex position in blocks.
    pub position: [f32; 3],
    /// Surface normal vector.
    pub normal: [f32; 3],
    /// Normalized texture coordinates (0.0 to 1.0).
    pub uv: [f32; 2],
}

/// A textured cuboid primitive with 6 faces (from MCP `ModelBox`).
#[derive(Debug, Clone, Copy)]
pub struct ModelBox {
    /// Minimum corner in model coordinates.
    pub origin: [f32; 3],
    /// Width, height, depth in model units.
    pub size: [f32; 3],
    /// UV offset on the texture sheet in pixels.
    pub uv: [f32; 2],
    /// Texture sheet dimensions in pixels (usually [64.0, 64.0] or [64.0, 32.0]).
    pub texture_size: [f32; 2],
    /// Dilation inflation applied outward along all axes (e.g. 0.25 or 0.5 for outer layers).
    pub dilation: f32,
    /// Whether horizontal UVs and X faces are mirrored (MCP `ModelRenderer.mirror`).
    pub mirror: bool,
}

impl ModelBox {
    /// Creates a new model box.
    #[must_use]
    pub const fn new(
        origin: [f32; 3],
        size: [f32; 3],
        uv: [f32; 2],
        texture_size: [f32; 2],
        dilation: f32,
    ) -> Self {
        Self {
            origin,
            size,
            uv,
            texture_size,
            dilation,
            mirror: false,
        }
    }

    /// Marks this box as horizontally mirrored (`ModelRenderer.mirror = true` in MCP).
    #[must_use]
    pub const fn mirrored(mut self) -> Self {
        self.mirror = true;
        self
    }

    /// Emits the 36 vertices (12 triangles) for this cuboid transformed by `transform`.
    pub fn emit_triangles(&self, transform: Mat4, out: &mut Vec<ModelVertex>) {
        let raw_x0 = self.origin[0] - self.dilation;
        let y0 = self.origin[1] - self.dilation;
        let z0 = self.origin[2] - self.dilation;
        let raw_x1 = self.origin[0] + self.size[0] + self.dilation;
        let y1 = self.origin[1] + self.size[1] + self.dilation;
        let z1 = self.origin[2] + self.size[2] + self.dilation;

        let (x0, x1) = if self.mirror {
            (raw_x1, raw_x0)
        } else {
            (raw_x0, raw_x1)
        };
        let flip_winding = self.mirror ^ (transform.determinant() < 0.0);

        let w = self.size[0];
        let h = self.size[1];
        let d = self.size[2];

        let tw = self.texture_size[0];
        let th = self.texture_size[1];
        let u = self.uv[0];
        let v = self.uv[1];

        out.reserve(if h == 0.0 { 6 } else { 36 });

        let col0 = transform.x_axis.truncate();
        let col1 = transform.y_axis.truncate();
        let col2 = transform.z_axis.truncate();
        let col3 = transform.w_axis.truncate();

        let x0_vec = col0 * x0;
        let x1_vec = col0 * x1;
        let y0_vec = col1 * y0;
        let y1_vec = col1 * y1;
        let z0_vec = col2 * z0 + col3;
        let z1_vec = col2 * z1 + col3;

        let c000 = (x0_vec + y0_vec + z0_vec).to_array();
        let c100 = (x1_vec + y0_vec + z0_vec).to_array();
        let c110 = (x1_vec + y1_vec + z0_vec).to_array();
        let c010 = (x0_vec + y1_vec + z0_vec).to_array();
        let c001 = (x0_vec + y0_vec + z1_vec).to_array();
        let c101 = (x1_vec + y0_vec + z1_vec).to_array();
        let c111 = (x1_vec + y1_vec + z1_vec).to_array();
        let c011 = (x0_vec + y1_vec + z1_vec).to_array();

        let x_sign = if self.mirror { -1.0 } else { 1.0 };
        let n_up_v = col1.normalize_or_zero();
        let n_south_v = col2.normalize_or_zero();
        let n_east_v = (col0 * x_sign).normalize_or_zero();

        let n_up = n_up_v.to_array();
        let n_down = (-n_up_v).to_array();
        let n_south = n_south_v.to_array();
        let n_north = (-n_south_v).to_array();
        let n_east = n_east_v.to_array();
        let n_west = (-n_east_v).to_array();

        // For 0-height flat plane boxes (such as ModelDragon wing membranes),
        // only emit the Up (+Y) sheet so top/bottom faces do not Z-fight when cull_mode is None.
        if h == 0.0 {
            emit_quad_oriented(
                out,
                [c011, c111, c110, c010],
                n_up,
                [
                    [(u + d) / tw, v / th],
                    [(u + d + w) / tw, v / th],
                    [(u + d + w) / tw, (v + d) / th],
                    [(u + d) / tw, (v + d) / th],
                ],
                flip_winding,
            );
            return;
        }

        // Standard 1.8 UV mapping layout from MCP ModelBox.java:
        // Down (-Y)
        emit_quad_oriented(
            out,
            [c000, c100, c101, c001],
            n_down,
            [
                [(u + d + w) / tw, (v + d) / th],
                [(u + d + 2.0 * w) / tw, (v + d) / th],
                [(u + d + 2.0 * w) / tw, v / th],
                [(u + d + w) / tw, v / th],
            ],
            flip_winding,
        );
        // Up (+Y)
        emit_quad_oriented(
            out,
            [c011, c111, c110, c010],
            n_up,
            [
                [(u + d) / tw, v / th],
                [(u + d + w) / tw, v / th],
                [(u + d + w) / tw, (v + d) / th],
                [(u + d) / tw, (v + d) / th],
            ],
            flip_winding,
        );
        // North (-Z)
        emit_quad_oriented(
            out,
            [c100, c000, c010, c110],
            n_north,
            [
                [(u + d + w) / tw, (v + d + h) / th],
                [(u + d) / tw, (v + d + h) / th],
                [(u + d) / tw, (v + d) / th],
                [(u + d + w) / tw, (v + d) / th],
            ],
            flip_winding,
        );
        // South (+Z)
        emit_quad_oriented(
            out,
            [c001, c101, c111, c011],
            n_south,
            [
                [(u + 2.0 * d + 2.0 * w) / tw, (v + d + h) / th],
                [(u + 2.0 * d + w) / tw, (v + d + h) / th],
                [(u + 2.0 * d + w) / tw, (v + d) / th],
                [(u + 2.0 * d + 2.0 * w) / tw, (v + d) / th],
            ],
            flip_winding,
        );
        // West (-X)
        emit_quad_oriented(
            out,
            [c000, c001, c011, c010],
            n_west,
            [
                [(u + d) / tw, (v + d + h) / th],
                [u / tw, (v + d + h) / th],
                [u / tw, (v + d) / th],
                [(u + d) / tw, (v + d) / th],
            ],
            flip_winding,
        );
        // East (+X)
        emit_quad_oriented(
            out,
            [c101, c100, c110, c111],
            n_east,
            [
                [(u + 2.0 * d + w) / tw, (v + d + h) / th],
                [(u + d + w) / tw, (v + d + h) / th],
                [(u + d + w) / tw, (v + d) / th],
                [(u + 2.0 * d + w) / tw, (v + d) / th],
            ],
            flip_winding,
        );
    }
}

fn emit_quad_oriented(
    out: &mut Vec<ModelVertex>,
    corners: [[f32; 3]; 4],
    normal: [f32; 3],
    uvs: [[f32; 2]; 4],
    flip_winding: bool,
) {
    if flip_winding {
        emit_quad(
            out,
            [corners[3], corners[2], corners[1], corners[0]],
            normal,
            [uvs[3], uvs[2], uvs[1], uvs[0]],
        );
    } else {
        emit_quad(out, corners, normal, uvs);
    }
}

fn emit_quad(
    out: &mut Vec<ModelVertex>,
    corners: [[f32; 3]; 4],
    normal: [f32; 3],
    uvs: [[f32; 2]; 4],
) {
    out.push(ModelVertex {
        position: corners[0],
        normal,
        uv: uvs[0],
    });
    out.push(ModelVertex {
        position: corners[1],
        normal,
        uv: uvs[1],
    });
    out.push(ModelVertex {
        position: corners[2],
        normal,
        uv: uvs[2],
    });
    out.push(ModelVertex {
        position: corners[0],
        normal,
        uv: uvs[0],
    });
    out.push(ModelVertex {
        position: corners[2],
        normal,
        uv: uvs[2],
    });
    out.push(ModelVertex {
        position: corners[3],
        normal,
        uv: uvs[3],
    });
}

/// Emits the 36 vertices (12 triangles) for a 3D miniature block item cuboid.
///
/// Unlike mob cuboids (which unwrap a skin texture sheet across 6 faces),
/// a dropped block entity in Minecraft 1.8 (`RenderEntityItem`) displays the
/// full block texture (0.0..1.0 UV span) across all six faces.
pub fn emit_block_item_cube(half_size: f32, transform: Mat4, out: &mut Vec<ModelVertex>) {
    let s = half_size;
    let x0 = -s;
    let y0 = -s;
    let z0 = -s;
    let x1 = s;
    let y1 = s;
    let z1 = s;

    let c000 = transform.transform_point3(Vec3::new(x0, y0, z0)).to_array();
    let c100 = transform.transform_point3(Vec3::new(x1, y0, z0)).to_array();
    let c110 = transform.transform_point3(Vec3::new(x1, y1, z0)).to_array();
    let c010 = transform.transform_point3(Vec3::new(x0, y1, z0)).to_array();
    let c001 = transform.transform_point3(Vec3::new(x0, y0, z1)).to_array();
    let c101 = transform.transform_point3(Vec3::new(x1, y0, z1)).to_array();
    let c111 = transform.transform_point3(Vec3::new(x1, y1, z1)).to_array();
    let c011 = transform.transform_point3(Vec3::new(x0, y1, z1)).to_array();

    let n_down = transform
        .transform_vector3(Vec3::new(0.0, -1.0, 0.0))
        .normalize_or_zero()
        .to_array();
    let n_up = transform
        .transform_vector3(Vec3::new(0.0, 1.0, 0.0))
        .normalize_or_zero()
        .to_array();
    let n_north = transform
        .transform_vector3(Vec3::new(0.0, 0.0, -1.0))
        .normalize_or_zero()
        .to_array();
    let n_south = transform
        .transform_vector3(Vec3::new(0.0, 0.0, 1.0))
        .normalize_or_zero()
        .to_array();
    let n_west = transform
        .transform_vector3(Vec3::new(-1.0, 0.0, 0.0))
        .normalize_or_zero()
        .to_array();
    let n_east = transform
        .transform_vector3(Vec3::new(1.0, 0.0, 0.0))
        .normalize_or_zero()
        .to_array();

    let full_face_uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

    emit_quad(
        out,
        [c000, c100, c101, c001],
        n_down,
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
    );
    emit_quad(out, [c011, c111, c110, c010], n_up, full_face_uvs);
    emit_quad(out, [c100, c000, c010, c110], n_north, full_face_uvs);
    emit_quad(out, [c001, c101, c111, c011], n_south, full_face_uvs);
    emit_quad(out, [c000, c001, c011, c010], n_west, full_face_uvs);
    emit_quad(out, [c101, c100, c110, c111], n_east, full_face_uvs);
}

/// Inline capacity of [`PartBoxes`], covering 99% of entity body parts
/// (1–4 cuboids per part: inner + outer skin layers, cow horns, wolf/ocelot heads)
/// without any heap allocation.
const INLINE_PART_BOXES: usize = 4;

/// Stack-first storage (`SmallVec<[ModelBox; 4]>`) for the cuboids of a [`ModelPart`].
///
/// Almost every entity [`ModelPart`] contains between 1 and 4 [`ModelBox`]es.
/// Storing up to [`INLINE_PART_BOXES`] cuboids inline on the stack eliminates
/// per-part heap allocations when constructing entity models on every frame,
/// while transparently spilling to a heap [`Vec`] for rare parts with more
/// than 4 cuboids (such as the 9-box magma cube body).
#[derive(Debug, Clone)]
pub enum PartBoxes {
    /// Up to [`INLINE_PART_BOXES`] cuboids stored directly on the stack.
    Inline {
        /// Fixed-size inline storage buffer.
        buf: [ModelBox; INLINE_PART_BOXES],
        /// Number of initialized elements in `buf` (`0..=INLINE_PART_BOXES`).
        len: u8,
    },
    /// Fallback heap vector when more than [`INLINE_PART_BOXES`] cuboids are added.
    Heap(Vec<ModelBox>),
}

impl Default for PartBoxes {
    fn default() -> Self {
        Self::new()
    }
}

impl PartBoxes {
    const PLACEHOLDER: ModelBox = ModelBox::new([0.0; 3], [0.0; 3], [0.0; 2], [0.0; 2], 0.0);

    /// Creates an empty inline cuboid list without heap allocation.
    #[must_use]
    pub const fn new() -> Self {
        Self::Inline {
            buf: [Self::PLACEHOLDER; INLINE_PART_BOXES],
            len: 0,
        }
    }

    /// Returns the number of cuboids in this part.
    #[must_use]
    #[inline]
    pub fn len(&self) -> usize {
        match self {
            Self::Inline { len, .. } => *len as usize,
            Self::Heap(v) => v.len(),
        }
    }

    /// Returns `true` when this part contains no cuboids.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Appends a cuboid, staying on the stack up to [`INLINE_PART_BOXES`] elements.
    #[inline]
    pub fn push(&mut self, b: ModelBox) {
        match self {
            Self::Inline { buf, len } => {
                let idx = *len as usize;
                if idx < INLINE_PART_BOXES {
                    buf[idx] = b;
                    *len += 1;
                } else {
                    let mut v = Vec::with_capacity(INLINE_PART_BOXES * 2);
                    v.extend_from_slice(buf);
                    v.push(b);
                    *self = Self::Heap(v);
                }
            }
            Self::Heap(v) => v.push(b),
        }
    }

    /// Removes all cuboids from this part.
    #[inline]
    pub fn clear(&mut self) {
        match self {
            Self::Inline { len, .. } => *len = 0,
            Self::Heap(v) => v.clear(),
        }
    }

    /// Shortens the cuboid list, keeping the first `new_len` cuboids.
    #[inline]
    pub fn truncate(&mut self, new_len: usize) {
        match self {
            Self::Inline { len, .. } => {
                if new_len < *len as usize {
                    *len = new_len as u8;
                }
            }
            Self::Heap(v) => v.truncate(new_len),
        }
    }

    /// Returns the cuboids as a slice.
    #[must_use]
    #[inline]
    pub fn as_slice(&self) -> &[ModelBox] {
        match self {
            Self::Inline { buf, len } => &buf[..*len as usize],
            Self::Heap(v) => v.as_slice(),
        }
    }

    /// Returns the cuboids as a mutable slice.
    #[must_use]
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [ModelBox] {
        match self {
            Self::Inline { buf, len } => &mut buf[..*len as usize],
            Self::Heap(v) => v.as_mut_slice(),
        }
    }
}

impl std::ops::Deref for PartBoxes {
    type Target = [ModelBox];

    #[inline]
    fn deref(&self) -> &[ModelBox] {
        self.as_slice()
    }
}

impl std::ops::DerefMut for PartBoxes {
    #[inline]
    fn deref_mut(&mut self) -> &mut [ModelBox] {
        self.as_mut_slice()
    }
}

impl<'a> IntoIterator for &'a PartBoxes {
    type Item = &'a ModelBox;
    type IntoIter = std::slice::Iter<'a, ModelBox>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

impl<'a> IntoIterator for &'a mut PartBoxes {
    type Item = &'a mut ModelBox;
    type IntoIter = std::slice::IterMut<'a, ModelBox>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.as_mut_slice().iter_mut()
    }
}

/// An articulated body part with pivot and local Euler angles.
#[derive(Debug, Clone)]
pub struct ModelPart {
    /// Pivot offset relative to parent/entity root (in units, 1 unit = 1/16 block).
    pub pivot: [f32; 3],
    /// Pitch, yaw, roll in radians.
    pub rotation: [f32; 3],
    /// Cuboids belonging to this part (stored inline on the stack up to 4 boxes).
    pub boxes: PartBoxes,
}

impl ModelPart {
    /// Creates an empty body part with the given pivot.
    #[must_use]
    pub const fn new(pivot: [f32; 3]) -> Self {
        Self {
            pivot,
            rotation: [0.0, 0.0, 0.0],
            boxes: PartBoxes::new(),
        }
    }

    /// Inflates every box of this part by `amount` pixels (the `modelSize`
    /// argument of the vanilla model constructors).
    pub fn grow(&mut self, amount: f32) {
        for shape in &mut self.boxes {
            shape.dilation += amount;
        }
    }

    /// Adds a box to this part.
    pub fn with_box(mut self, b: ModelBox) -> Self {
        self.boxes.push(b);
        self
    }

    /// Computes the local transformation matrix for this part.
    #[must_use]
    pub fn transform(&self, parent: Mat4) -> Mat4 {
        let p = Vec3::new(self.pivot[0], self.pivot[1], self.pivot[2]);
        parent
            * Mat4::from_translation(p)
            * Mat4::from_rotation_z(self.rotation[2])
            * Mat4::from_rotation_y(self.rotation[1])
            * Mat4::from_rotation_x(self.rotation[0])
    }

    /// Emits all boxes in this part.
    pub fn emit(&self, parent: Mat4, out: &mut Vec<ModelVertex>) {
        let t = self.transform(parent);
        for b in &self.boxes {
            b.emit_triangles(t, out);
        }
    }
}

// ---------------------------------------------------------------------------
// Texture-slot registry types
// ---------------------------------------------------------------------------

/// Identifies a texture in the entity render pipeline.
///
/// Each variant maps to one GPU texture bind group. Adding a new mob
/// requires adding a variant here and registering the texture in
/// [`EntityTextureRegistry`](crate::EntityTextureRegistry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureSlot {
    /// Classic (4px arm) player skin.
    Steve,
    /// Slim (3px arm) player skin.
    Alex,
    /// Zombie mob texture.
    Zombie,
    /// Skeleton mob texture.
    Skeleton,
    /// Creeper mob texture.
    Creeper,
    /// Cow mob texture.
    Cow,
    /// Pig mob texture.
    Pig,
    /// The saddle drawn over a pig (`pig_saddle.png`).
    PigSaddle,
    /// The red mushroom block texture (`mushroom_red.png`), drawn on a mooshroom.
    MushroomRed,
    /// The soft black blob drawn under entities (`shadow.png`).
    Shadow,
    /// The wither while it is being spawned (`wither_invulnerable.png`).
    WitherInvulnerable,
    /// The boat (`boat.png`).
    Boat,
    /// The minecart (`minecart.png`).
    Minecart,
    /// The chest (`chest/normal.png`), carried by a chest minecart.
    Chest,
    /// The trapped chest (`chest/trapped.png`).
    ChestTrapped,
    /// The ender chest (`chest/ender.png`).
    ChestEnder,
    /// The large chest (`chest/normal_double.png`, 128x64).
    ChestDouble,
    /// The large trapped chest (`chest/trapped_double.png`, 128x64).
    ChestTrappedDouble,
    /// The sign (`sign.png`).
    Sign,
    /// A banner design, composed at run time from `banner_base.png` and the
    /// pattern masks. The number is the hash of the design
    /// (`BannerDesign::slot` in the client); the texture is not in the
    /// static table.
    Banner(u64),
    /// The glyphs of the font atlas as black on transparent, for the text of
    /// signs. Made from the UI font at run time, not read from the jar.
    SignText,
    /// The book above an enchanting table (`enchanting_table_book.png`).
    EnchantingBook,
    /// The ender crystal (`endercrystal/endercrystal.png`).
    EnderCrystal,
    /// The experience orb (`experience_orb.png`).
    ExperienceOrb,
    /// The sheet of paintings (`painting/paintings_kristoffer_zetterstrand.png`).
    Painting,
    /// The knot of a leash (`lead_knot.png`).
    LeashKnot,
    /// A plain white texel, for what is drawn without a texture (lightning).
    Lightning,
    /// The particle sheet (`particle/particles.png`), of which the bobber is a cell.
    Particles,
    /// A plain black texel: the line of a fishing rod.
    FishLine,
    /// The two browns of the rope of a leash.
    Leash,
    /// The rays of a dying dragon: white to magenta along a 64 x 1 strip.
    DragonRay,
    /// The ray between an ender crystal and the dragon it heals
    /// (`endercrystal/endercrystal_beam.png`), which scrolls along the ray.
    DragonBeam,
    /// The beam of a beacon (`entity/beacon_beam.png`), which scrolls up.
    BeaconBeam,
    /// The beam of a guardian (`entity/guardian_beam.png`), which scrolls
    /// along it and is drawn opaque in the tinted pipeline.
    GuardianBeam,
    /// The sky layer of an end portal (`environment/end_sky.png`), which is
    /// drawn opaque in the tinted pipeline.
    EndSky,
    /// The swirl layers of an end portal (`entity/end_portal.png`).
    EndPortal,
    /// The dragon while it dies (`enderdragon/dragon_exploding.png`): the
    /// dragon texture whose alpha says in which order the body dissolves.
    DragonExploding,
    /// The arrow (`arrow.png`), flying or stuck in a body.
    Arrow,
    /// The ghast while it charges a fireball (`ghast_shooting.png`).
    GhastShooting,
    /// The glowing eyes of a spider (`spider_eyes.png`), added over its body.
    SpiderEyes,
    /// The glowing eyes of an enderman (`enderman_eyes.png`).
    EndermanEyes,
    /// The glowing eyes of the dragon (`dragon_eyes.png`).
    DragonEyes,
    /// The swirl of a charged creeper (`creeper_armor.png`).
    CreeperCharge,
    /// The swirl of a wounded wither (`wither_armor.png`).
    WitherAura,
    /// The enchantment glint (`enchanted_item_glint.png`).
    EnchantGlint,
    /// A strip of flames, `0` for `fire_layer_0` and `1` for `fire_layer_1`.
    Fire(u8),
    /// Sheep base body texture (`sheep.png`).
    Sheep,
    /// Sheep wool overlay texture (`sheep_fur.png`).
    SheepWool,
    /// Chicken mob texture.
    Chicken,
    /// Spider mob texture.
    Spider,
    /// Cave Spider mob texture.
    CaveSpider,
    /// Enderman mob texture.
    Enderman,
    /// Slime inner/outer texture.
    Slime,
    /// Magma Cube texture.
    MagmaCube,
    /// Zombie Pigman texture.
    ZombiePigman,
    /// Villager texture.
    Villager,
    /// Zombie Villager texture.
    ZombieVillager,
    /// Witch texture.
    Witch,
    /// Iron Golem texture.
    IronGolem,
    /// Snowman / Snow Golem texture.
    Snowman,
    /// Armour stand texture (`armorstand/wood.png`).
    ArmorStand,
    /// Wolf texture.
    Wolf,
    /// Mooshroom cow texture.
    Mooshroom,
    /// Squid texture.
    Squid,
    /// Bat texture.
    Bat,
    /// Blaze texture.
    Blaze,
    /// Ender Dragon texture.
    Dragon,
    /// Endermite texture.
    Endermite,
    /// Ghast texture.
    Ghast,
    /// Guardian texture.
    Guardian,
    /// Elder guardian texture.
    GuardianElder,
    /// Horse texture.
    Horse,
    /// Ocelot texture.
    Ocelot,
    /// Rabbit texture.
    Rabbit,
    /// Silverfish texture.
    Silverfish,
    /// Wither boss texture.
    Wither,
    /// Tamed wolf texture.
    WolfTame,
    /// Angry wolf texture.
    WolfAngry,
    /// Wolf collar overlay, tinted with the collar dye.
    WolfCollar,
    /// Black (tuxedo) ocelot.
    OcelotBlack,
    /// Red (tabby) ocelot.
    OcelotRed,
    /// Siamese ocelot.
    OcelotSiamese,
    /// White rabbit.
    RabbitWhite,
    /// Black rabbit.
    RabbitBlack,
    /// Gold rabbit.
    RabbitGold,
    /// Salt and pepper rabbit.
    RabbitSalt,
    /// Black and white rabbit.
    RabbitWhiteSplotched,
    /// The rabbit named Toast.
    RabbitToast,
    /// The killer bunny.
    RabbitCaerbannog,
    /// Plain villager (no profession texture).
    VillagerPlain,
    /// Librarian villager.
    VillagerLibrarian,
    /// Priest villager.
    VillagerPriest,
    /// Smith villager.
    VillagerSmith,
    /// Butcher villager.
    VillagerButcher,
    /// Wither skeleton.
    SkeletonWither,
    /// Donkey.
    HorseDonkey,
    /// Mule.
    HorseMule,
    /// Zombie horse.
    HorseZombie,
    /// Skeleton horse.
    HorseSkeleton,
    /// The skin of a player, by the index the texture cache gave it.
    Skin(u32),
    /// The texture of a custom entity model of a resource pack (CEM), by the
    /// index the model registry gave it.
    Cem(u32),
    /// An alternative texture of a mob from a resource pack (Random
    /// Entities), by the index the registry gave it.
    Random(u32),
    /// The cape of a player, by the index the texture cache gave it.
    Cape(u32),
    /// One frame of a third-party cape (ADR-0081), by the index the cape
    /// cache gave it. Apart from [`Self::Cape`] so the two caches never
    /// hand out the same slot.
    CustomCape(u32),
    /// A horse coat composed from a base colour and a marking, keyed by the
    /// metadata variant (`base | marking << 8`).
    HorseCoat(u16),
    /// The armour texture of a material; `leggings` picks `layer_2`.
    Armor {
        /// The material.
        material: ArmorMaterial,
        /// Whether it is the leggings texture (`layer_2`).
        leggings: bool,
    },
    /// The `leather` texture multiplied by a dye colour (`0xRRGGBB`).
    LeatherArmor {
        /// Whether it is the leggings texture (`layer_2`).
        leggings: bool,
        /// The dye colour.
        color: u32,
    },
    /// The undyed leather overlay texture.
    LeatherOverlay {
        /// Whether it is the leggings texture (`layer_2`).
        leggings: bool,
    },
}

impl TextureSlot {
    /// Whether the texture is added over the frame (the glowing layers) and
    /// repeats, instead of replacing it.
    #[must_use]
    pub const fn is_additive(self) -> bool {
        matches!(
            self,
            Self::SpiderEyes
                | Self::EndermanEyes
                | Self::DragonEyes
                | Self::CreeperCharge
                | Self::WitherAura
                | Self::EnchantGlint
                | Self::Lightning
                | Self::DragonRay
                | Self::DragonBeam
                | Self::BeaconBeam
                | Self::EndPortal
        )
    }

    /// Whether the texture repeats past its edge: the glowing layers, the
    /// guardian beam and the sky of the end portal, whose coordinates scroll
    /// (`GL_REPEAT`).
    #[must_use]
    pub const fn repeats(self) -> bool {
        self.is_additive() || matches!(self, Self::GuardianBeam | Self::EndSky)
    }

    /// Whether this is an armour texture, which stays visible on an invisible
    /// entity.
    #[must_use]
    pub const fn is_armor(self) -> bool {
        matches!(
            self,
            Self::Armor { .. } | Self::LeatherArmor { .. } | Self::LeatherOverlay { .. }
        )
    }
}

/// A mesh layer tagged with its texture slot.
///
/// Most entities produce a single layer; the sheep produces two (body + wool).
/// The render loop groups vertices by slot for batched GPU upload.
pub struct MeshLayer {
    /// Which texture this geometry uses.
    pub slot: TextureSlot,
    /// Model-space vertices to be world-transformed and batched.
    pub vertices: Vec<ModelVertex>,
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn humanoid_model_vertex_count() {
        let model = HumanoidModel::new(false);
        let mesh = model.emit_mesh();
        assert_eq!(mesh.len(), 432);
    }

    #[test]
    fn quadruped_model_vertex_count() {
        let model = QuadrupedModel::cow();
        let mesh = model.emit_mesh();
        assert_eq!(mesh.len(), 324);
    }

    #[test]
    fn pig_model_vertex_count() {
        let model = QuadrupedModel::pig();
        let mesh = model.emit_mesh();
        assert_eq!(mesh.len(), 252);
    }

    #[test]
    fn chicken_model_vertex_count() {
        let model = ChickenModel::new();
        let mesh = model.emit_mesh();
        assert_eq!(mesh.len(), 288);
    }

    #[test]
    fn the_cow_udder_hangs_under_the_belly_towards_the_rear() {
        // Regression: the udder was drawn on the back of the cow.
        let cow = QuadrupedModel::cow();
        let transform = cow
            .body
            .transform(Mat4::from_scale(Vec3::splat(1.0 / 16.0)));
        let bounds = |shape: &ModelBox| {
            let mut mesh = Vec::new();
            shape.emit_triangles(transform, &mut mesh);
            let axis = |i: usize| {
                let values = mesh.iter().map(|v| v.position[i]);
                (
                    values.clone().fold(f32::INFINITY, f32::min),
                    values.fold(f32::NEG_INFINITY, f32::max),
                )
            };
            (axis(1), axis(2))
        };
        let ((body_bottom, body_top), (body_front, body_rear)) = bounds(&cow.body.boxes[0]);
        let ((udder_bottom, udder_top), (udder_front, udder_rear)) = bounds(&cow.body.boxes[1]);
        assert!(
            (udder_top - body_bottom).abs() < 1e-4,
            "{udder_top} {body_bottom}"
        );
        assert!(udder_bottom < body_bottom && udder_top < body_top);
        // MCP: the body spans z -8..10 and the udder z 4..10, in pixels.
        assert!((body_front + 0.5).abs() < 1e-4 && (body_rear - 10.0 / 16.0).abs() < 1e-4);
        assert!((udder_front - 0.25).abs() < 1e-4 && (udder_rear - 10.0 / 16.0).abs() < 1e-4);
    }

    #[test]
    fn pig_and_sheep_bodies_span_the_mcp_extents() {
        // Regression: the bodies kept the MCP boxes in a y-up frame, which
        // swapped their front and rear faces.
        let extents = |body: &ModelPart| {
            let mut mesh = Vec::new();
            body.emit(Mat4::from_scale(Vec3::splat(1.0 / 16.0)), &mut mesh);
            let axis = |i: usize| {
                let values = mesh.iter().map(|v| v.position[i] * 16.0);
                (
                    values.clone().fold(f32::INFINITY, f32::min),
                    values.fold(f32::NEG_INFINITY, f32::max),
                )
            };
            (axis(1), axis(2))
        };
        let close =
            |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
        // MCP y 5 + (-7..1) and z 2 + (-10..6), mirrored to y up.
        let (y, z) = extents(&QuadrupedModel::pig().body);
        assert!(
            close(y, (6.0, 14.0)) && close(z, (-8.0, 8.0)),
            "{y:?} {z:?}"
        );
        let (y, z) = extents(&SheepModel::new().body);
        assert!(
            close(y, (12.0, 18.0)) && close(z, (-8.0, 8.0)),
            "{y:?} {z:?}"
        );
    }

    #[test]
    fn pig_legs_reach_ground() {
        let model = QuadrupedModel::pig();
        let mesh = model.emit_mesh();
        let min_y = mesh
            .iter()
            .map(|v| v.position[1])
            .fold(f32::INFINITY, f32::min);
        assert!(min_y.abs() < 0.01, "pig feet should reach Y≈0, got {min_y}");
    }

    #[test]
    fn chicken_legs_reach_ground() {
        let model = ChickenModel::new();
        let mesh = model.emit_mesh();
        let min_y = mesh
            .iter()
            .map(|v| v.position[1])
            .fold(f32::INFINITY, f32::min);
        assert!(
            min_y.abs() < 0.01,
            "chicken feet should reach Y≈0, got {min_y}"
        );
    }

    #[test]
    fn skeleton_model_vertex_count() {
        let model = HumanoidModel::skeleton();
        let mesh = model.emit_mesh();
        assert_eq!(mesh.len(), 252);
    }

    #[test]
    fn creeper_model_vertex_count() {
        let model = CreeperModel::new();
        let mesh = model.emit_mesh();
        // 6 boxes: head, body, 4 legs (6 * 36 = 216 vertices).
        // (MCP ModelCreeper.render renders head, body, leg1..4; creeperArmor is an unrendered field).
        assert_eq!(mesh.len(), 216);
    }

    #[test]
    fn sheep_model_vertex_count() {
        let model = SheepModel::new();
        let body = model.emit_body_mesh();
        let wool = model.emit_wool_mesh();
        assert_eq!(body.len(), 216);
        assert_eq!(wool.len(), 216);
    }

    #[test]
    fn creeper_legs_reach_ground() {
        let model = CreeperModel::new();
        let mesh = model.emit_mesh();
        let min_y = mesh
            .iter()
            .map(|v| v.position[1])
            .fold(f32::INFINITY, f32::min);
        assert!(
            min_y.abs() < 0.01,
            "creeper feet should reach Y≈0, got {min_y}"
        );
    }

    #[test]
    fn sheep_legs_reach_ground() {
        let model = SheepModel::new();
        let mesh = model.emit_body_mesh();
        let min_y = mesh
            .iter()
            .map(|v| v.position[1])
            .fold(f32::INFINITY, f32::min);
        assert!(
            min_y.abs() < 0.01,
            "sheep feet should reach Y≈0, got {min_y}"
        );
    }

    #[test]
    fn all_mobs_emit_valid_meshes() {
        assert!(!SpiderModel::new().emit_mesh().is_empty());
        assert!(!EndermanModel::new().emit_mesh().is_empty());
        assert!(!SlimeModel::slime(1.0).emit_inner_mesh().is_empty());
        assert!(!SlimeModel::magma_cube(1.0).emit_inner_mesh().is_empty());
        assert!(!VillagerModel::villager().emit_mesh().is_empty());
        assert!(!VillagerModel::witch().emit_mesh().is_empty());
        assert!(!IronGolemModel::new().emit_mesh().is_empty());
        assert!(!SnowmanModel::new().emit_mesh().is_empty());
        assert!(!WolfModel::new().emit_mesh().is_empty());
        assert!(!SquidModel::new().emit_mesh().is_empty());
        assert!(!BatModel::new().emit_mesh().is_empty());
        assert!(!BlazeModel::new().emit_mesh().is_empty());
        assert!(!DragonModel::new().emit_mesh().is_empty());
        assert!(!EndermiteModel::new().emit_mesh().is_empty());
        assert!(!GhastModel::new().emit_mesh().is_empty());
        assert!(!GuardianModel::new().emit_mesh().is_empty());
        assert!(!HorseModel::new().emit_mesh().is_empty());
        assert!(!OcelotModel::new().emit_mesh().is_empty());
        assert!(!RabbitModel::new().emit_mesh().is_empty());
        assert!(!SilverfishModel::new().emit_mesh().is_empty());
        assert!(!WitherModel::new().emit_mesh().is_empty());
    }

    #[test]
    fn every_mob_tilts_its_head_down_when_it_looks_down() {
        // Regression: several models kept the MCP sign of the head pitch,
        // but flipping y turns x rotations around (`pose.rs` negates them
        // for the biped), so a pig, cow, sheep, chicken, creeper or snowman
        // looking down raised its head.
        macro_rules! pitch_of {
            ($model:expr) => {{
                let mut model = $model;
                model.set_angles(0.0, 0.0, 0.0, 30.0);
                model.head.rotation[0]
            }};
        }
        let mut snowman = SnowmanModel::new();
        snowman.set_angles(0.0, 30.0);
        let pitches = [
            ("cow", pitch_of!(QuadrupedModel::cow())),
            ("pig", pitch_of!(QuadrupedModel::pig())),
            ("sheep", pitch_of!(SheepModel::new())),
            ("chicken", pitch_of!(ChickenModel::new())),
            ("creeper", pitch_of!(CreeperModel::new())),
            ("snowman", snowman.head.rotation[0]),
            ("villager", pitch_of!(VillagerModel::villager())),
            ("wolf", pitch_of!(WolfModel::new())),
            ("spider", pitch_of!(SpiderModel::new())),
            ("enderman", {
                let mut enderman = EndermanModel::new();
                enderman.set_pose(&HumanoidPose {
                    head_pitch: 30.0,
                    ..HumanoidPose::default()
                });
                enderman.head.rotation[0]
            }),
            ("iron golem", pitch_of!(IronGolemModel::new())),
            ("ocelot", pitch_of!(OcelotModel::new())),
        ];
        for (name, pitch) in pitches {
            assert!(
                (pitch + 30.0_f32.to_radians()).abs() < 1e-5,
                "{name}: {pitch}"
            );
        }
    }

    #[test]
    fn a_sheep_steps_like_the_other_quadrupeds() {
        // Regression: the sheep legs swung opposite to the pig and cow.
        let mut sheep = SheepModel::new();
        sheep.set_angles(1.0, 1.0, 0.0, 0.0);
        let mut cow = QuadrupedModel::cow();
        cow.set_angles(1.0, 1.0, 0.0, 0.0);
        assert!((sheep.leg1.rotation[0] - cow.leg1.rotation[0]).abs() < 1e-6);
        assert!((sheep.leg2.rotation[0] - cow.leg2.rotation[0]).abs() < 1e-6);
    }
}

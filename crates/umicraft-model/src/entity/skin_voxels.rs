// SPDX-License-Identifier: MIT OR Apache-2.0

//! The outer layer of a player skin as voxels, one per opaque pixel
//! (ADR-0106).
//!
//! The pixels of an outer box sit on the surface cells of a grid of the size
//! of that box; a pixel on an edge shares its cell with the pixel of the next
//! face. The client scales the grid about its centre so the voxels stand out
//! of the body. The mesh depends only on the pixels and the arm width, so it
//! is built once per skin and posed by a matrix.

use super::{HumanoidModel, ModelBox, ModelPart, ModelVertex};

/// Edge of a skin sheet, in pixels.
const SHEET: usize = 64;
/// The alpha test of the entity pass (`entity.wgsl`: 0.1) in a byte.
const MIN_ALPHA: u8 = 26;

/// The six faces as `(axis, positive side)`, in the order -x, +x, -y, +y, -z, +z.
const FACES: [(usize, bool); 6] = [
    (0, false),
    (0, true),
    (1, false),
    (1, true),
    (2, false),
    (2, true),
];

/// The voxels of one outer part.
#[derive(Debug, Clone, Default)]
pub struct VoxelPart {
    /// The centre of the outer box, in pixels from the pivot of the part.
    pub center: [f32; 3],
    /// Triangles, six vertices a quad as the corners `a b c a c d`; positions
    /// in pixels from the pivot.
    pub vertices: Vec<ModelVertex>,
}

/// The voxels of the six outer parts of a skin, in the order of
/// [`HumanoidModel::parts`].
#[derive(Debug, Clone, Default)]
pub struct SkinVoxels {
    /// Head, body, right arm, left arm, right leg, left leg.
    pub parts: [VoxelPart; 6],
}

impl SkinVoxels {
    /// Builds the voxels of a 64×64 RGBA skin, or `None` for any other size
    /// (an HD skin keeps the flat layer).
    #[must_use]
    pub fn build(rgba: &[u8], is_slim: bool) -> Option<Self> {
        if rgba.len() != SHEET * SHEET * 4 {
            return None;
        }
        let model = HumanoidModel::new(is_slim);
        Some(Self {
            parts: model.parts().map(|part| voxel_part(rgba, part)),
        })
    }
}

/// The voxels of the second box of `part`, the layer over the skin.
fn voxel_part(rgba: &[u8], part: &ModelPart) -> VoxelPart {
    let Some(shape) = part.boxes.get(1) else {
        return VoxelPart::default();
    };
    let size = shape.size.map(|edge| edge as usize);
    let index = |cell: [usize; 3]| (cell[2] * size[1] + cell[1]) * size[0] + cell[0];
    // The texel each face of a cell shows, for the faces that lie on the box.
    let mut cells: Vec<[Option<(usize, usize)>; 6]> = vec![[None; 6]; size.iter().product()];
    for (face, (axis, positive)) in FACES.into_iter().enumerate() {
        let mut limit = size;
        limit[axis] = 1;
        for z in 0..limit[2] {
            for y in 0..limit[1] {
                for x in 0..limit[0] {
                    let mut cell = [x, y, z];
                    cell[axis] = if positive { size[axis] - 1 } else { 0 };
                    let (tx, ty) = texel(shape, size, face, cell);
                    if rgba[(ty * SHEET + tx) * 4 + 3] >= MIN_ALPHA {
                        cells[index(cell)][face] = Some((tx, ty));
                    }
                }
            }
        }
    }

    let mut vertices = Vec::new();
    for z in 0..size[2] {
        for y in 0..size[1] {
            for x in 0..size[0] {
                let cell = [x, y, z];
                let texels = cells[index(cell)];
                let Some(any) = texels.into_iter().flatten().next() else {
                    continue;
                };
                for (face, (axis, positive)) in FACES.into_iter().enumerate() {
                    let mut next = cell;
                    next[axis] = if positive {
                        cell[axis] + 1
                    } else {
                        cell[axis].wrapping_sub(1)
                    };
                    if next[axis] < size[axis] && cells[index(next)].iter().any(Option::is_some) {
                        continue; // touching another voxel
                    }
                    let min = [0, 1, 2].map(|a| shape.origin[a] + cell[a] as f32);
                    let (tx, ty) = texels[face].unwrap_or(any);
                    // The centre of the texel: the whole face has its colour.
                    let uv = [
                        (tx as f32 + 0.5) / SHEET as f32,
                        (ty as f32 + 0.5) / SHEET as f32,
                    ];
                    push_face(&mut vertices, min, axis, positive, uv);
                }
            }
        }
    }
    VoxelPart {
        center: [0, 1, 2].map(|a| shape.origin[a] + shape.size[a] / 2.0),
        vertices,
    }
}

/// The texel of `cell` on `face`, with the 1.8 box unwrap of
/// [`ModelBox::emit_triangles`].
fn texel(shape: &ModelBox, size: [usize; 3], face: usize, cell: [usize; 3]) -> (usize, usize) {
    let [w, h, d] = size;
    let [i, j, k] = cell;
    let (u, v) = (shape.uv[0] as usize, shape.uv[1] as usize);
    let side_row = v + d + h - 1 - j;
    match face {
        0 => (u + d - 1 - k, side_row),
        1 => (u + d + w + k, side_row),
        2 => (u + d + w + i, v + d - 1 - k),
        3 => (u + d + i, v + d - 1 - k),
        4 => (u + d + i, side_row),
        _ => (u + 2 * d + 2 * w - 1 - i, side_row),
    }
}

/// One face of the unit cube whose low corner is `min`.
fn push_face(out: &mut Vec<ModelVertex>, min: [f32; 3], axis: usize, positive: bool, uv: [f32; 2]) {
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    let corner = |da: f32, db: f32| {
        let mut at = min;
        at[axis] += if positive { 1.0 } else { 0.0 };
        at[a] += da;
        at[b] += db;
        at
    };
    let mut normal = [0.0; 3];
    normal[axis] = if positive { 1.0 } else { -1.0 };
    let quad = [
        corner(0.0, 0.0),
        corner(1.0, 0.0),
        corner(1.0, 1.0),
        corner(0.0, 1.0),
    ];
    let order = if positive {
        [0, 1, 2, 0, 2, 3]
    } else {
        [0, 3, 2, 0, 2, 1]
    };
    out.extend(order.map(|n| ModelVertex {
        position: quad[n],
        normal,
        uv,
    }));
}

#[cfg(test)]
mod tests {
    use glam::{Mat2, Mat4, Vec2, Vec3};

    use super::*;

    const HEAD: usize = 0;
    const RIGHT_ARM: usize = 2;
    const CUBE: usize = 36;

    fn blank() -> Vec<u8> {
        vec![0; SHEET * SHEET * 4]
    }

    fn paint(skin: &mut [u8], x: usize, y: usize) {
        skin[(y * SHEET + x) * 4..][..4].copy_from_slice(&[255, 0, 0, 255]);
    }

    fn count(skin: &[u8]) -> usize {
        let voxels = SkinVoxels::build(skin, false).expect("a 64x64 skin");
        voxels.parts.iter().map(|part| part.vertices.len()).sum()
    }

    #[test]
    fn a_transparent_skin_has_no_vertex() {
        assert_eq!(count(&blank()), 0);
    }

    #[test]
    fn a_single_pixel_is_one_cube() {
        let mut skin = blank();
        paint(&mut skin, 44, 12); // the middle of the front of the hat
        assert_eq!(count(&skin), CUBE);
    }

    #[test]
    fn two_touching_pixels_share_no_inner_face() {
        let mut skin = blank();
        paint(&mut skin, 43, 12);
        paint(&mut skin, 44, 12);
        assert_eq!(count(&skin), 2 * CUBE - 2 * 6);
    }

    #[test]
    fn the_two_pixels_of_an_edge_make_one_cube() {
        let mut skin = blank();
        // The front and a side of the hat meet in this column.
        paint(&mut skin, 40, 12);
        paint(&mut skin, 39, 12);
        assert_eq!(count(&skin), CUBE);
    }

    #[test]
    fn classic_and_slim_sleeves_have_their_widths() {
        let mut skin = blank();
        for y in 32..48 {
            for x in 40..56 {
                paint(&mut skin, x, y);
            }
        }
        let width = |slim| {
            let voxels = SkinVoxels::build(&skin, slim).expect("skin");
            let xs = voxels.parts[RIGHT_ARM]
                .vertices
                .iter()
                .map(|v| v.position[0]);
            xs.clone().fold(f32::MIN, f32::max) - xs.fold(f32::MAX, f32::min)
        };
        assert_eq!(width(false), 4.0);
        assert_eq!(width(true), 3.0);
    }

    #[test]
    fn an_image_that_is_not_a_skin_has_no_voxels() {
        assert!(SkinVoxels::build(&[0; 64 * 32 * 4], false).is_none());
    }

    /// Every outer face of every voxel shows the texel the flat box shows at
    /// the same place, on all six faces of all six parts.
    #[test]
    fn a_voxel_face_shows_the_texel_of_the_flat_layer() {
        let skin = vec![255; SHEET * SHEET * 4];
        let voxels = SkinVoxels::build(&skin, false).expect("skin");
        let model = HumanoidModel::new(false);
        let mut checked = 0;
        for (part, voxel) in model.parts().into_iter().zip(&voxels.parts) {
            let mut flat = Vec::new();
            let mut shape = part.boxes[1];
            shape.dilation = 0.0;
            shape.emit_triangles(Mat4::IDENTITY, &mut flat);
            for quad in flat.chunks_exact(6) {
                let normal = Vec3::from(quad[0].normal);
                let axis = (0..3).find(|&a| normal[a] != 0.0).expect("an axis");
                let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                let flat2 = |v: &ModelVertex| Vec2::new(v.position[a], v.position[b]);
                let plane = quad[0].position[axis];
                // The uv is affine over the face: solve it from one triangle.
                let [p0, p1, p2] = [0, 1, 2].map(|n| flat2(&quad[n]));
                let [t0, t1, t2] = [0, 1, 2].map(|n| Vec2::from(quad[n].uv));
                let weights = Mat2::from_cols(p1 - p0, p2 - p0).inverse();
                for face in voxel.vertices.chunks_exact(6) {
                    if Vec3::from(face[0].normal) != normal || face[0].position[axis] != plane {
                        continue;
                    }
                    let middle = face.iter().map(flat2).sum::<Vec2>() / 6.0;
                    // Two corners count twice, on a diagonal: the mean is the centre.
                    let weight = weights * (middle - p0);
                    let expected = t0 + (t1 - t0) * weight.x + (t2 - t0) * weight.y;
                    assert!(
                        expected.distance(Vec2::from(face[0].uv)) < 1e-4,
                        "normal {normal}: {expected} != {:?}",
                        face[0].uv
                    );
                    checked += 1;
                }
            }
        }
        // 2 * (wh + wd + hd) pixels a box.
        assert_eq!(checked, 384 + 352 + 4 * 224);
        assert!(!voxels.parts[HEAD].vertices.is_empty());
    }
}

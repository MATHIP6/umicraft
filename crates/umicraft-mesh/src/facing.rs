// SPDX-License-Identifier: MIT OR Apache-2.0

//! Which way a quad faces, for the renderer's facing culling (perf 3, P3-2f).
//!
//! A section's quads that face away from the eye are never seen: the GPU
//! culls their triangles, but only after shading their vertices, and an
//! integrated GPU is bound by that. The renderer groups the quads by facing
//! and skips the groups that face away; the mesher classifies each quad once,
//! on its worker thread, so the upload on the render thread only places them.
//!
//! The facing comes from the winding (counter-clockwise is the front, as the
//! terrain pipelines cull) and the quad's plane, not from the `normal`
//! attribute, so the skip is exact even for a quad whose normal is only used
//! for shading.

use crate::Vertex;

/// The facing of a quad that lies on no axis plane (a plant's diagonal, a
/// rotated model element): the renderer always draws it.
pub const ANY_FACING: u8 = 6;

/// The facing of `quad` (its four corners): the [`Face`](crate::Face)
/// number (west, east, down, up, north, south) of the axis plane it lies on,
/// turned to that face's side; [`ANY_FACING`] when it is on no axis plane.
#[must_use]
pub fn quad_facing(quad: &[Vertex; 4]) -> u8 {
    let corner = |index: usize| glam::Vec3::from(quad[index].position);
    let normal = (corner(1) - corner(0)).cross(corner(2) - corner(0));
    let size = normal.abs();
    let axis = if size.x >= size.y && size.x >= size.z {
        0
    } else if size.y >= size.z {
        1
    } else {
        2
    };
    let dominant = size[axis];
    let on_axis =
        dominant > 0.0 && (0..3).all(|other| other == axis || size[other] <= dominant * 1e-4);
    let plane = quad[0].position[axis];
    let tolerance = 1e-4 * plane.abs().max(1.0);
    let flat = quad
        .iter()
        .all(|vertex| (vertex.position[axis] - plane).abs() <= tolerance);
    if on_axis && flat {
        (axis * 2 + usize::from(normal[axis] > 0.0)) as u8
    } else {
        ANY_FACING
    }
}

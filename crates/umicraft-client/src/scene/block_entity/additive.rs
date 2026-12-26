// SPDX-License-Identifier: MIT OR Apache-2.0

//! What the tile entities drawn with the unlit entity pipelines share (the
//! beacon beam, the end portal).
//!
//! The additive pass (`entity.wgsl`, `fs_additive`) adds `texture * tint` to the
//! frame, with no light and no alpha test. The tint is the vertex `light` word
//! (`0xBBGGRR`), the same encoding the glowing mob layers use.

use umicraft_render::EntityVertex;

/// The `light` word that tints an additive vertex; channels are clamped to
/// `0..=1`.
pub(super) fn tint_word([red, green, blue]: [f32; 3]) -> u32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    channel(red) | (channel(green) << 8) | (channel(blue) << 16)
}

/// An additive vertex; the normal is unused by the pass.
pub(super) fn vertex(position: [f32; 3], uv: [f32; 2], tint: u32) -> EntityVertex {
    EntityVertex {
        position,
        normal: [0.0, 1.0, 0.0],
        uv,
        light: tint,
    }
}

/// The two triangles of the quad `[a, b, c, d]`: the entity pipelines draw
/// triangle lists.
pub(super) fn quad([a, b, c, d]: [EntityVertex; 4]) -> [EntityVertex; 6] {
    [a, b, c, a, c, d]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quad_is_two_triangles_that_cover_it() {
        // Regression: the beacon beam and the end portal gave four vertices a
        // face to a pipeline that draws triangles.
        let corners = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
        let vertices = quad(corners.map(|[x, z]| vertex([x, 0.0, z], [x, z], 0)));
        let area: f32 = vertices
            .chunks(3)
            .map(|triangle| {
                let [a, b, c] = [0, 1, 2].map(|at| glam::Vec3::from(triangle[at].position));
                (b - a).cross(c - a).y / 2.0
            })
            .sum();
        assert_eq!(area, 1.0);
    }

    #[test]
    fn the_tint_packs_red_green_blue_and_clamps() {
        let word = tint_word([1.0, 0.5, -1.0]);
        assert_eq!(word & 0xFF, 255);
        assert_eq!((word >> 8) & 0xFF, 128);
        assert_eq!(word >> 16, 0);
    }
}

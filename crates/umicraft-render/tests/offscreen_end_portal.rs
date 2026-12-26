// SPDX-License-Identifier: MIT OR Apache-2.0

//! Opt-in offscreen test of the two passes of an end portal: the opaque sky
//! hides the ground, and the swirls on the same plane are added to it.
//!
//! Run with `cargo test -p umicraft-render --test offscreen_end_portal -- --ignored`.

use std::sync::Arc;

use glam::Vec3;
use umicraft_mesh::{mesh_chunk, ChunkSnapshot};
use umicraft_render::{Camera, EntityVertex, Overlay, Renderer};
use umicraft_world::{BlockState, ChunkColumn, ChunkPos};

const SIZE: u32 = 64;

/// Looks down on the middle of a stone floor.
fn draw(renderer: &mut Renderer) -> [u8; 3] {
    let mut camera = Camera::new(Vec3::new(8.0, 66.0, 8.0), 0.0, -1.5);
    camera.set_aspect(SIZE, SIZE);
    renderer
        .render(&camera, &Overlay::new(SIZE, SIZE))
        .expect("render");
    let picture = renderer.read_pixels().expect("pixels").rgba;
    let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    [picture[at], picture[at + 1], picture[at + 2]]
}

/// A surface over the floor whose light word is the colour `tint`.
fn surface(tint: u32) -> [EntityVertex; 6] {
    let origin = Camera::new(Vec3::new(8.0, 66.0, 8.0), 0.0, -1.5)
        .render_origin()
        .as_vec3();
    let [a, b, c, d] = [[4.0, 4.0], [4.0, 12.0], [12.0, 12.0], [12.0, 4.0]];
    [a, b, c, a, c, d].map(|[x, z]| EntityVertex {
        position: (Vec3::new(x, 61.75, z) - origin).to_array(),
        normal: [0.0, 1.0, 0.0],
        uv: [0.0; 2],
        light: tint,
    })
}

#[test]
#[ignore = "needs a GPU adapter"]
fn the_sky_of_the_portal_hides_the_ground_under_the_swirls() {
    let mut renderer = Renderer::new_offscreen(SIZE, SIZE).expect("offscreen renderer");
    let pos = ChunkPos::new(0, 0);
    let mut column = ChunkColumn::new(pos);
    for z in 0..16 {
        for x in 0..16 {
            column.set_block(x, 60, z, BlockState::new(1, 0));
        }
    }
    let snapshot = ChunkSnapshot::from_columns(pos, [Arc::new(column)]);
    renderer.upload_mesh(pos, &mesh_chunk(pos, &snapshot));
    let texture = renderer.create_entity_texture(&[255; 4], 1, 1);

    let ground = draw(&mut renderer);
    // Unlit stone is dark, but well over the tolerance below.
    assert!(ground.iter().all(|&channel| channel > 5), "{ground:?}");

    let (sky, swirl) = (surface(0x1A_1A1A), surface(0x30_2010));
    renderer.upload_tinted_entities(&[(&sky, texture.bind_group())]);
    renderer.upload_additive_entities(&[(&swirl, texture.bind_group())]);
    let portal = draw(&mut renderer);
    for (is, expected) in portal.into_iter().zip([0x2A_u8, 0x3A, 0x4A]) {
        assert!(is.abs_diff(expected) <= 1, "{portal:?}");
    }
}

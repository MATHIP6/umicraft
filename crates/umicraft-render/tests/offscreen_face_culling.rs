// SPDX-License-Identifier: MIT OR Apache-2.0

//! Opt-in offscreen test of the facing culling (perf 3, P3-2f): terrain with
//! steps, pillars, an overhang and plants must look the same with and without
//! the culling, from above, from below an overhang and from inside a section.
//!
//! Run with `cargo test -p umicraft-render --test offscreen_face_culling -- --ignored`.

use std::sync::Arc;

use glam::Vec3;
use umicraft_mesh::{mesh_chunk, ChunkSnapshot};
use umicraft_render::{Camera, Overlay, Renderer};
use umicraft_world::{BlockState, ChunkColumn, ChunkPos};

const SIZE: u32 = 128;
const STONE: BlockState = BlockState::new(1, 0);

/// Ground at y = 60 rising in steps, pillars, a slab of stone overhead at
/// y = 72, and tall grass and torches on the ground.
fn column(pos: ChunkPos) -> ChunkColumn {
    let mut column = ChunkColumn::new(pos);
    for z in 0..16 {
        for x in 0..16 {
            let top = 60 + (x / 4) as i32 + (z / 8) as i32;
            for y in 0..=top {
                column.set_block(x, y as usize, z, STONE);
            }
            if (x + z) % 7 == 0 {
                for y in top + 1..top + 6 {
                    column.set_block(x, y as usize, z, STONE);
                }
            } else if (x * 3 + z) % 5 == 0 {
                column.set_block(x, (top + 1) as usize, z, BlockState::new(31, 1));
            } else if (x + 2 * z) % 11 == 0 {
                column.set_block(x, (top + 1) as usize, z, BlockState::new(50, 5));
            }
            if (4..12).contains(&x) && (4..12).contains(&z) {
                column.set_block(x, 72, z, STONE);
            }
        }
    }
    column
}

fn render(culling: bool, eye: Vec3, yaw: f32, pitch: f32) -> (Vec<u8>, u64) {
    let mut renderer = Renderer::new_offscreen(SIZE, SIZE).expect("offscreen renderer");
    renderer.set_face_culling(culling);
    let columns: Vec<(ChunkPos, Arc<ChunkColumn>)> = (-1..=1)
        .flat_map(|x| (-1..=1).map(move |z| ChunkPos::new(x, z)))
        .map(|pos| (pos, Arc::new(column(pos))))
        .collect();
    for (pos, _) in &columns {
        let snapshot = ChunkSnapshot::from_columns(
            *pos,
            columns
                .iter()
                .filter(|(other, _)| (other.x - pos.x).abs() <= 1 && (other.z - pos.z).abs() <= 1)
                .map(|(_, column)| Arc::clone(column)),
        );
        renderer.upload_mesh(*pos, &mesh_chunk(*pos, &snapshot));
    }
    let mut camera = Camera::new(eye, yaw, pitch);
    camera.set_aspect(SIZE, SIZE);
    renderer
        .render(&camera, &Overlay::new(SIZE, SIZE))
        .expect("render");
    let pixels = renderer.read_pixels().expect("pixels").rgba;
    (pixels, renderer.visible_terrain_vertices().0)
}

#[test]
#[ignore = "requires a GPU adapter"]
fn the_culled_frame_matches_the_full_one_from_every_side() {
    let views = [
        // Above, looking down at the steps and pillars.
        (Vec3::new(8.0, 90.0, 30.0), 0.0, -0.7),
        // Under the overhang, looking up and across.
        (Vec3::new(8.5, 69.5, 8.5), 1.0, 0.5),
        // Low, between pillars, looking along +x.
        (Vec3::new(-10.0, 64.5, 3.5), -1.57, -0.1),
        // From the north side, looking south (+z) at the other faces.
        (Vec3::new(8.0, 85.0, -25.0), std::f32::consts::PI, -0.6),
    ];
    for (index, (eye, yaw, pitch)) in views.into_iter().enumerate() {
        let (culled, fewer) = render(true, eye, yaw, pitch);
        let (full, all) = render(false, eye, yaw, pitch);
        assert!(
            fewer < all,
            "view {index}: {fewer} vertices culled of {all}"
        );
        let different = culled
            .chunks(4)
            .zip(full.chunks(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(different, 0, "view {index}: {different} pixels differ");
        let sky = full.chunks(4).filter(|p| *p == &full[..4]).count();
        assert!(
            sky < (SIZE * SIZE) as usize,
            "view {index} shows only one colour"
        );
    }
}

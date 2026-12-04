// SPDX-License-Identifier: MIT OR Apache-2.0

//! Opt-in offscreen test of the region lines (the WorldEdit selection).
//!
//! Run with `cargo test -p umicraft-render --test offscreen_region -- --ignored`
//! on a machine with a wgpu adapter.

use std::sync::Arc;

use glam::Vec3;
use umicraft_mesh::{Mesh, Vertex, VertexLight};
use umicraft_render::{Camera, DebugLine, Image, Overlay, Renderer};
use umicraft_world::ChunkPos;

const WIDTH: u32 = 128;
const HEIGHT: u32 = 96;

/// A wall at `z = -5` facing the camera.
fn wall() -> Mesh {
    let vertex = |x: f32, y: f32| Vertex {
        position: [x, y, -5.0],
        normal: [0.0, 0.0, 1.0],
        uv: [0.0, 0.0],
        layer: 0,
        light: VertexLight::DAY.pack(),
        tint: umicraft_mesh::tint::WHITE,
    };
    Mesh {
        vertices: vec![
            vertex(-8.0, 70.0),
            vertex(8.0, 70.0),
            vertex(8.0, 90.0),
            vertex(-8.0, 90.0),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Mesh::default()
    }
}

fn frame(renderer: &mut Renderer) -> Image {
    let mut camera = Camera::new(Vec3::new(0.0, 80.0, 0.0), 0.0, 0.0);
    camera.set_aspect(WIDTH, HEIGHT);
    renderer
        .render(&camera, &Overlay::new(WIDTH, HEIGHT))
        .expect("render");
    renderer.read_pixels().expect("read pixels")
}

fn differing(a: &Image, b: &Image) -> usize {
    a.rgba
        .chunks_exact(4)
        .zip(b.rgba.chunks_exact(4))
        .filter(|(x, y)| x != y)
        .count()
}

#[test]
#[ignore = "requires a GPU adapter"]
fn region_lines_show_in_front_and_through_blocks_only_when_asked() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    renderer.upload_mesh(ChunkPos::new(0, -1), &wall());
    let line = |z: f32| -> Arc<[DebugLine]> {
        Arc::from([DebugLine {
            from: [-2.0, 80.0, z],
            to: [2.0, 80.0, z],
            color: [1.0, 0.0, 0.0, 1.0],
        }])
    };
    let bare = frame(&mut renderer);

    renderer.set_region_lines(Some(&line(-3.0)), 3.0, false);
    assert!(differing(&bare, &frame(&mut renderer)) > 20, "in front");

    let behind = line(-7.0);
    renderer.set_region_lines(Some(&behind), 3.0, false);
    assert_eq!(differing(&bare, &frame(&mut renderer)), 0, "hidden");
    renderer.set_region_lines(Some(&behind), 3.0, true);
    assert!(differing(&bare, &frame(&mut renderer)) > 20, "seen through");

    renderer.set_region_lines(None, 3.0, true);
    assert_eq!(differing(&bare, &frame(&mut renderer)), 0, "cleared");
}

// SPDX-License-Identifier: MIT OR Apache-2.0

//! CPU cost of writing a chunk mesh into an arena page: the packing into the
//! 28-byte chunk vertex (`chunk_vertex`), against the plain copy of the
//! 44-byte mesher vertices the arena made before. 24 576 vertices, the
//! opaque mesh of a busy column (6 144 quads).

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use umicraft_mesh::{Vertex, VertexLight};
use umicraft_render::chunk_vertex::{pack_chunk_vertices, CHUNK_VERTEX_BYTES};

const VERTICES: usize = 24_576;

fn vertices() -> Vec<Vertex> {
    let normals = [
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, -1.0],
    ];
    (0..VERTICES)
        .map(|index| Vertex {
            position: [index as f32, (index % 256) as f32, 3.0],
            normal: normals[index / 4 % 4],
            uv: [0.0, 1.0],
            layer: (index % 300) as u32,
            light: VertexLight::new(15, 7, VertexLight::AO_OPEN, true).pack(),
            tint: umicraft_mesh::tint::WHITE,
        })
        .collect()
}

fn arena_write(criterion: &mut Criterion) {
    let vertices = vertices();
    let mut full = vec![0_u8; std::mem::size_of_val(vertices.as_slice())];
    criterion.bench_function("arena_write/copy_full_vertices", |bencher| {
        bencher.iter(|| {
            full.copy_from_slice(bytemuck::cast_slice(black_box(&vertices)));
            black_box(&full);
        });
    });
    let mut packed = vec![0_u8; VERTICES * CHUNK_VERTEX_BYTES as usize];
    criterion.bench_function("arena_write/pack_chunk_vertices", |bencher| {
        bencher.iter(|| {
            pack_chunk_vertices(black_box(&vertices), |at, bytes| {
                packed[at..at + bytes.len()].copy_from_slice(bytes);
            });
            black_box(&packed);
        });
    });
}

criterion_group!(benches, arena_write);
criterion_main!(benches);

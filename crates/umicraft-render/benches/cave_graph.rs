// SPDX-License-Identifier: MIT OR Apache-2.0

//! Cost of one cave-culling fill (perf 3, P3-1d) at the reaches the renderer
//! uses: 16, and 24 (the cap at render distance 32).

use std::collections::HashMap;
use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use umicraft_mesh::visibility::Connectivity;
use umicraft_render::cave_graph::CaveGraph;
use umicraft_world::ChunkPos;

/// Terrain-like columns: the four lowest sections mostly closed (solid ground
/// with a cave now and then), everything above open air.
fn world(reach: i32) -> HashMap<ChunkPos, [Connectivity; 16]> {
    let mut seed = 0x9E37_79B9_u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut map = HashMap::new();
    for x in -reach..=reach {
        for z in -reach..=reach {
            let mut sections = [Connectivity::OPEN; 16];
            for section in sections.iter_mut().take(4) {
                if next() % 10 < 7 {
                    *section = Connectivity::CLOSED;
                }
            }
            map.insert(ChunkPos::new(x, z), sections);
        }
    }
    map
}

fn fill(c: &mut Criterion) {
    for reach in [16, 24] {
        let map = world(reach);
        let mut graph = CaveGraph::default();
        let mut version = 0;
        c.bench_function(&format!("cave_graph/fill_reach_{reach}"), |b| {
            b.iter(|| {
                version += 1;
                graph.update((8.0, 72.0, 8.0), reach, version, |pos| map.get(&pos));
                black_box(graph.mask(ChunkPos::new(1, 1)))
            });
        });
    }
}

criterion_group!(benches, fill);
criterion_main!(benches);

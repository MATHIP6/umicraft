// SPDX-License-Identifier: MIT OR Apache-2.0

//! The compact vertex the chunk arena stores (28 bytes instead of the
//! mesher's 44-byte [`Vertex`]).
//!
//! The terrain shader reads the normal of a chunk vertex only to pick the
//! 1.8 face brightness (`BlockModelRenderer.EnumNeighborInfo`: top 1.0, bottom
//! 0.5, west/east 0.6, north/south 0.8), so the normal becomes a two-bit
//! shade code next to the light nibbles, and the texture layer (below 4096)
//! fits in 16 bits. The vertices are packed while they are written into the
//! arena page, so the mesher, the moving blocks and the items keep the full
//! [`Vertex`].

use bytemuck::Zeroable;
use umicraft_mesh::Vertex;

/// One packed chunk vertex, as the `vs_chunk` entry point of `terrain.wgsl`
/// reads it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ChunkVertex {
    /// World-space position.
    pub position: [f32; 3],
    /// Texture coordinates.
    pub uv: [f32; 2],
    /// Texture-array layer.
    pub layer: u16,
    /// Bits 0..=11: block light, sky light and AO nibbles of
    /// [`Vertex::light`]; bits 12..=13: the shade code ([`shade_code`]).
    pub lighting: u16,
    /// Biome tint, `0x00RRGGBB`.
    pub tint: u32,
}

/// Bytes of one [`ChunkVertex`].
pub const CHUNK_VERTEX_BYTES: u64 = std::mem::size_of::<ChunkVertex>() as u64;

/// The vertex attributes of [`ChunkVertex`].
pub(crate) const CHUNK_ATTRIBUTES: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Uint16x2, 3 => Uint32];

/// The shade bit of [`Vertex::light`] (`VertexLight::pack`).
const SHADE_BIT: u32 = 1 << 12;
/// The light and AO nibbles of [`Vertex::light`].
const LEVEL_BITS: u32 = 0xFFF;

/// The brightness code of a vertex: 0 for an unshaded vertex or a top face
/// (1.0), 1 for a bottom face (0.5), 2 for a west or east face (0.6), 3 for a
/// north or south face (0.8). Same tests, in the same order, as `face_shade`
/// in `terrain.wgsl`.
fn shade_code(vertex: &Vertex) -> u16 {
    let [x, y, _] = vertex.normal;
    if vertex.light & SHADE_BIT == 0 || y > 0.5 {
        0
    } else if y < -0.5 {
        1
    } else if x.abs() > 0.5 {
        2
    } else {
        3
    }
}

impl ChunkVertex {
    /// Packs a mesher vertex.
    #[must_use]
    pub fn pack(vertex: &Vertex) -> Self {
        Self {
            position: vertex.position,
            uv: vertex.uv,
            layer: u16::try_from(vertex.layer).unwrap_or(u16::MAX),
            lighting: (vertex.light & LEVEL_BITS) as u16 | shade_code(vertex) << 12,
            tint: vertex.tint,
        }
    }
}

/// Vertices packed on the stack before each copy into the staging memory.
const PACK_BATCH: usize = 64;

/// Packs `vertices` and hands the bytes to `write` in order, as
/// `(byte offset, bytes)` blocks of up to [`PACK_BATCH`] vertices.
///
/// The arena writes into the queue's staging view, which wgpu 30 only lets
/// a caller fill through `copy_from_slice` on sub-slices: packing a block on
/// the stack and copying it once keeps the write allocation-free and the
/// number of copies low.
pub fn pack_chunk_vertices(vertices: &[Vertex], mut write: impl FnMut(usize, &[u8])) {
    let mut block = [ChunkVertex::zeroed(); PACK_BATCH];
    for (index, batch) in vertices.chunks(PACK_BATCH).enumerate() {
        for (slot, vertex) in block.iter_mut().zip(batch) {
            *slot = ChunkVertex::pack(vertex);
        }
        let bytes: &[u8] = bytemuck::cast_slice(&block[..batch.len()]);
        write(index * PACK_BATCH * CHUNK_VERTEX_BYTES as usize, bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vertex(normal: [f32; 3], light: u32) -> Vertex {
        Vertex {
            position: [1.0, 2.0, 3.0],
            normal,
            uv: [0.25, 0.75],
            layer: 37,
            light,
            tint: 0x0012_3456,
        }
    }

    #[test]
    fn the_layout_is_28_bytes() {
        assert_eq!(CHUNK_VERTEX_BYTES, 28);
        assert_eq!(std::mem::offset_of!(ChunkVertex, uv), 12);
        assert_eq!(std::mem::offset_of!(ChunkVertex, layer), 20);
        assert_eq!(std::mem::offset_of!(ChunkVertex, lighting), 22);
        assert_eq!(std::mem::offset_of!(ChunkVertex, tint), 24);
    }

    #[test]
    fn position_uv_layer_tint_and_light_nibbles_are_kept() {
        let packed = ChunkVertex::pack(&vertex([0.0, 1.0, 0.0], 0xABC | SHADE_BIT));
        assert_eq!(packed.position, [1.0, 2.0, 3.0]);
        assert_eq!(packed.uv, [0.25, 0.75]);
        assert_eq!(packed.layer, 37);
        assert_eq!(packed.tint, 0x0012_3456);
        assert_eq!(packed.lighting & 0xFFF, 0xABC);
    }

    #[test]
    fn the_shade_code_follows_the_face() {
        let code = |normal, light| ChunkVertex::pack(&vertex(normal, light)).lighting >> 12;
        assert_eq!(code([0.0, 1.0, 0.0], SHADE_BIT), 0, "top");
        assert_eq!(code([0.0, -1.0, 0.0], SHADE_BIT), 1, "bottom");
        assert_eq!(code([-1.0, 0.0, 0.0], SHADE_BIT), 2, "west");
        assert_eq!(code([1.0, 0.0, 0.0], SHADE_BIT), 2, "east");
        assert_eq!(code([0.0, 0.0, 1.0], SHADE_BIT), 3, "south");
        assert_eq!(code([0.0, -1.0, 0.0], 0), 0, "a plant keeps its brightness");
    }

    #[test]
    fn packing_fills_the_staging_bytes_in_order() {
        // More than one stack block, the last one partial.
        let vertices: Vec<Vertex> = (0..PACK_BATCH * 2 + 5)
            .map(|index| {
                let mut v = vertex([0.0, -1.0, 0.0], SHADE_BIT);
                v.layer = index as u32;
                v
            })
            .collect();
        let mut out = vec![0; vertices.len() * CHUNK_VERTEX_BYTES as usize];
        pack_chunk_vertices(&vertices, |offset, bytes| {
            out[offset..offset + bytes.len()].copy_from_slice(bytes);
        });
        let packed: &[ChunkVertex] = bytemuck::cast_slice(&out);
        let expected: Vec<ChunkVertex> = vertices.iter().map(ChunkVertex::pack).collect();
        assert_eq!(packed, expected.as_slice());
    }
}

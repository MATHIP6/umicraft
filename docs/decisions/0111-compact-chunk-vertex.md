# 0111. Compact chunk vertex in the arena

Status: accepted (owner request, 2026-12-20). Extends ADR-0104.

## Context

The chunk arena (ADR-0104) stored the mesher's 44-byte `Vertex`: position, a full
normal, uv, a 32-bit layer, the packed light and the tint. The terrain shader reads the
normal only to pick the 1.8 face brightness, and layers stay below 4096. On a machine
without a dedicated GPU, upload bandwidth and video memory are shared with the CPU.

## Decision

- The arena stores `umicraft_render::chunk_vertex::ChunkVertex`, 28 bytes: position,
  uv, a 16-bit layer, 16 bits of lighting (the block, sky and AO nibbles, and a two-bit
  shade code: top or unshaded, bottom, west/east, north/south) and the tint.
- The vertices are packed while they are written into the page
  (`Queue::write_buffer_with`, blocks of 64 on the stack): no allocation, and the
  mesher, the moving blocks, the dropped items, the cracks and the icons keep the full
  vertex.
- Three chunk pipelines (solid, cutout, translucent) use the `vs_chunk` entry point;
  the others keep `vs_main`. Both share `terrain_vertex` and the same fragment code.
- A uniform-light fragment shortcut (one lightmap entry for a quad of even light) is left out:
  it needs a lightmap table in the camera uniform that Umicraft does not have.

## Consequences

- 36 % fewer bytes per chunk vertex: smaller uploads, and an arena page holds 57 %
  more vertices.
- The CPU packing costs about what the old plain copy did (`docs/perf-log.md`).
- The offscreen test `the_packed_chunk_vertex_keeps_the_1_8_face_shading` checks the
  shade codes on the GPU, on both draw paths.

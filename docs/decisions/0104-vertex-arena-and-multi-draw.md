# ADR-0104: Chunk vertices in a shared arena, drawn with indirect multi-draws

Status: accepted (2026-12-01)
Deciders: project owner
Related: perf 3 plan (`docs/tasks/perf3/README.md`, P3-2b and P3-2c), ADR-0058
(F2: F2-4c "one buffer per chunk kept"), ADR-0103 (facing culling)

## Context

F2 kept one vertex buffer per chunk pass and one `draw_indexed` per run. Two
measurements of perf 3 changed the picture:

* On a machine with a dedicated GPU (a colleague's GTX 1660) the frame is
  CPU-bound: at RD 32 the render thread takes 4.54 ms and the GPU 1.66 ms.
* With the submit thread off, `CommandEncoder::finish` and `submit` take about
  3.7 ms of the render thread at RD 32 on the laptop: wgpu validates and
  encodes each of the 6 300 draws of the frame there. Facing culling
  (ADR-0103) quadrupled the opaque draws.

## Decision

* **Arena** (`src/arena.rs`): chunk passes live in pages of 64 MiB (about
  1.5 M vertices) instead of a buffer each. A pass is a range of a page,
  rounded up to 256 vertices; first-fit allocation, frees merge with their
  neighbours, pages stay for the rest of the session (`clear` empties them for
  a new world). Uploads go through `Queue::write_buffer` into the page.
* **Draws**: a run is drawn with `base_vertex` = the first vertex of its range,
  so all runs of a page share one vertex buffer binding.
* **Multi-draw** (`renderer/indirect.rs`): the runs of a page and a list
  (solid, cutout, translucent) become `DrawIndexedIndirectArgs` in one buffer,
  written when the visible lists change, drawn with
  `multi_draw_indexed_indirect`; adapters without
  `DownlevelFlags::INDIRECT_EXECUTION` keep the direct draws, and
  `Renderer::set_multi_draw(false)` forces them (`--bench-ab multi-draw`).
  `UMICRAFT_MULTI_DRAW=0` forces them too, so a player whose driver draws
  the multi-draws wrong can play without them: the change was validated on
  one GPU only before it shipped.
* The translucent passes have an arena of their own, so their far-to-near
  list changes page, and therefore multi-draw, as seldom as possible.
* The translucent list keeps its far-to-near order: indirect draws run in
  the order of their arguments.

## Consequences

* Arena alone (direct draws with `base_vertex`): render CPU at RD 32
  6.45 → 4.95 ms, RD 16 2.08 → 1.83 ms, on the laptop with the submit thread
  off; GPU time unchanged.
* Multi-draw: render CPU at RD 32 4.74 → 3.53-3.66 ms; the terrain is 37 +
  87 calls instead of 5 333 + 975. Pixels identical to direct draws (GPU
  test). With the arena: render CPU at RD 32 6.45 → 3.53 ms.
* VRAM: the pages hold the peak of a session, rounded to 64 MiB, plus up to
  255 vertices per pass of padding.
* The design follows Horizon's `gfx/arena.rs` and `gfx/page_runs.rs`
  documentation (`docs/sources.md`); the code is our own.

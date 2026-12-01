# Perf 3 — Terrain at high render distance (lessons from Horizon)

Status: **phase 0 done except P3-0d** (2026-11-29); **phase 1 done** (2026-11-30: P3-1c, P3-1d kept; P3-1b off by default; P3-1a not kept); numbers in `docs/perf-log.md`. Follows F2
(`docs/tasks/f2/README.md`) and perf 2 (`docs/tasks/perf2/README.md`).
An ADR is due before phase 2 starts (it reverses the "not done" of F2-4c and F2-3c).

## Why

The owner noticed that Horizon (a Rust rewrite of a later release, MIT, source
checked out next to this repository as `../horizon/`) runs smoother than Umicraft.
This plan reads how Horizon renders terrain and picks what applies to us.

**Clean-room note.** Horizon is built partly from decompiled game code (its
`research-lock.json` pins a decompiler). We take **designs only**, never code: each
step below is written from its description here and from wgpu's documentation, and
cites Horizon's public docs in `docs/sources.md` as the origin of the idea.

## What Horizon does that we do not

Read at `../horizon/` (2026-11-29). Paths are Horizon's.

| # | Horizon | Umicraft today | Where Horizon documents it |
|---|---|---|---|
| H1 | **One vertex arena** for every section: large pages, a free list, ranges rounded up to 256-vertex blocks. A frame binds a page once. | One `create_buffer_init` per chunk column and pass (`chunk_pass.rs:192`, `:340`); one `set_vertex_buffer` + `draw_indexed` per chunk (`renderer/draw.rs:423`). F2-4c "not done". | `crates/horizon-client-render/src/gfx/arena.rs` |
| H2 | **Indirect multi-draw**: one `multi_draw_indexed_indirect` per (arena page, distance band). The section origin is an instance attribute (`first_instance`). Where multi-draw is emulated (Metal), a compute pass flattens the draws into one index list. | 193 opaque + 69 translucent draws at RD 8; about 4× more at RD 16, 16× at RD 32. Mesa on Intel pays per draw. | `gfx/page_runs.rs`, `gfx/flat.rs` |
| H3 | **Section-relative 24-byte vertex**: `pos: [f32; 3]` (section-relative), `uv: [u16; 2]` fixed point, `layer: u16`, `light: u16`, `color: u32` (tint × shade × AO, no normal). | 44-byte vertex with **absolute** world `position` and a `normal` (`umicraft-mesh/src/vertex.rs:10`). F2-3c tried a 16-byte fully packed vertex: 70 % slower (decode cost). | `mesher.rs` `TerrainVertex` |
| H4 | **Two-phase GPU occlusion culling**: phase 1 draws what was visible last test; a Hi-Z pyramid (compute) tests every other section box; phase 2 draws the newly seen ones with GPU-written instance counts. Fallback: box raster with forced early depth. Horizon measures about half of the solid vertices hidden from the ground at RD 16, more at 32. | Frustum + cave culling only. | `gfx/cull.rs`, docs/graphics.md |
| H5 | **Cave culling off the render thread**, on dense arrays around the camera; frames use the last finished graph and never wait; a newly meshed section is propagated into the current graph at once. | `CaveGraph` runs on the render thread, cached per camera section, **reach capped at 24 chunks** (`renderer/terrain.rs:232`). | `gfx/occlusion.rs` |
| H6 | **Resident sections stored densely by column**: a column outside the frustum rejects its sections in one test, sections are reached by index, not by hashing. | Partly: interval projection per column (2026-11-10), but chunk maps are hashed per frame. | `gfx/resident.rs` |
| H7 | **Submit thread**: `CommandEncoder::finish`, `submit` and `present` run on their own thread; the window thread builds the next frame (about 0.1 ms+ per frame, more with many passes). | All on the window thread. | `gfx/submit.rs` |
| H8 | **One reused staging belt** for per-frame buffer and texture writes, recorded into the frame's encoder. `write_buffer`/`write_texture` allocate a staging buffer per call (spikes on animated sprite ticks). | `queue.write_buffer` per call (sky, overlays, entities arena, animations). | `gfx/upload.rs` |
| H9 | **mimalloc** global allocator; optional counting with **per-thread slots** (no shared atomics). | System allocator wrapped by `CountingAllocator` with global `fetch_add` (contended across mesh workers when tracking is on). | `crates/horizon-threads`, docs/memory.md |
| H10 | **Benchmarks that show the gap**: fixed flights at RD 8/16/32, a `travel` run (arena pages scramble after unload/reload), and an **A/B switch run** (blocks B A A B …, so drift cancels); a slow-frame ring with spans; render capture + offline replay. | `--bench-scene` (static worlds orbited, RD 8 by default, `--bench-scenario chunks16/32`) and `--bench-stream` (one burst). No flight with streaming, no A/B. | docs/benchmark.md, docs/graphics.md |

Not taken: distant-terrain LOD (needs terrain the server never sends us), server
ticking work (we are a client), shader packs.

## Expected effect, honestly

Our static RD 8 scene already runs at 0.47 ms, so no step here will show there. H1–H5
matter at **RD 16–32 on an integrated GPU** (this machine: Intel RPL-P, Mesa),
where draw count, vertex bandwidth and hidden overdraw dominate. Horizon's own
before/after on an RTX 4080 at RD 16 went from 2.7–7 ms GPU to 0.2–0.9 ms, but
that mixes many changes; we will only trust our own numbers.

## Phase 0 results (2026-11-29)

`--bench-flight` on this laptop (Intel RPL-P, Mesa), 1280x720 offscreen:

| RD | frame mean | 1 % low | render CPU | GPU | draws (opaque + translucent) |
|---|---|---|---|---|---|
| 8 | 4.16 ms | 108 fps | 1.01 ms | 2.52 ms | 108 + 78 |
| 16 | 8.23 ms | 65 fps | 2.41 ms | 4.86 ms | 365 + 262 |
| 32 | 29.40 ms | 26 fps | 9.51 ms | 17.93 ms | 1 330 + 963 |

- CPU and GPU time both grow with the draw count: phase 2 (arena + multi-draw)
  targets both.
- Translucent draws are 42 % of the draws (the sea): the translucent arena of
  P3-2b matters as much as the solid one.
- At RD 32 the start view takes **27.5 s** to appear: the upload budget is a fixed
  1 MiB per frame (`world_view/meshing.rs:30`), so slow frames load slowly. P3-4c
  becomes "a budget in time or bytes per second, not per frame"; the 24-byte vertex
  (P3-2a) also fits 1.8× more columns in the same bytes.
- `--bench-ab cave-culling` at RD 16: cave culling saves 1.25 ± 0.23 ms per frame.

## Before phase 2: what the GPU time is made of (2026-11-30)

Measured with the per-pass GPU times and vertex counts now in the flight report
(perf-log 2026-11-30):

- The opaque terrain pass is 88 % of the GPU time at RD 32 (19.5 of 22 ms).
- It follows the **vertex count** (0.5 M, 1.5 M, 6.7 M opaque vertices at RD
  8, 16, 32; about 2.9 ns each), not the pixels (16x fewer: −6 %) and not the
  draws (twice as many: no change, GPU or CPU).
- About half of the opaque quads face away from the camera (all down faces
  and one side per horizontal axis, for the sections not around the camera).
  The GPU culls their triangles only after running the vertex shader.

So on this GPU, phase 2 should start with what removes vertices, then what
makes each cheaper; the arena and multi-draw save CPU, which matters on a
machine with a dedicated GPU but not here:

| Step | Content | Expected here |
|---|---|---|
| P3-2f (**done**, ADR-0103: RD 32 45.7 → 71 fps, RD 16 166 → 217 fps; +0.8 ms render CPU at RD 32) | **Face-direction culling**: the mesher orders each section's opaque quads by facing (±X, ±Y, ±Z, other); a section draws only the groups whose plane the camera can see (+X when the eye is east of the section's west side, and so on; "other" always). Up to 7 draws per section instead of one run: free here. | Opaque vertices −40 to −50 % in flight, GPU at RD 32 22 → ~13 ms |
| P3-2a | 24-byte vertex (below). Less to fetch and fewer varyings. | −10 to −25 % of what remains, to measure |
| P3-2b, P3-2c | Arena and multi-draw. | CPU only: P3-2f quadrupled the opaque draws (render CPU at RD 32 3.1 ms), which multi-draw makes one call per page again |


Each step is a small commit with a test, and a measurement in `docs/perf-log.md`.

### Phase 0 — Measure where it hurts (prerequisite)

| Step | Content | Done when |
|---|---|---|
| P3-0a (**done**) | `--bench-flight`: the existing scene generator at `--view-distance` (8, 16, 32), the camera flown along a fixed straight path at 16 blocks/s for 12 s, chunks streamed in as it goes. Report: mean, p50/p95/p99/p99.9, 1 %/0.1 % lows, CPU ms (frame minus GPU waits), GPU ms per pass, draws/frame, vertices/frame. | One command prints the report; baseline at RD 8/16/32 in perf-log. |
| P3-0b (**done**) | `--bench-ab SWITCH`: alternate 4 s blocks B A A B B A A B on the flight end point, discard 2 s after each switch. Switches: `cave-culling`, later `gpu-culling`, `section-draws`. | A/B report with both arms' means and spread. |
| P3-0c (**done**) | Slow-frame ring: keep the last 256 frames over N ms with their largest spans (puffin spans already exist). | `UMICRAFT_SPIKES=20` logs the ring on exit (target `umicraft::spikes`). |
| P3-0d | Run Horizon's `horizon-client --benchmark standard --render-distance 16` on the same machine, to put a number on "smoother". Different game version and content: a reference, not a target. | Numbers in perf-log. |

### Phase 1 — Cheap wins (independent, any order)

| Step | Content |
|---|---|
| P3-1a (H9) (**measured, not kept** on Linux: no gain, see perf-log; Windows still to measure) | mimalloc as the global allocator (licence check in `deny.toml`). Counting moves to per-thread slots so turning it on does not serialise mesh workers. Criterion on `mesh/*` and bench-stream. |
| P3-1b (H7) (**done, off by default**, ADR-0102: render CPU −0.7 to −1.9 ms on the laptop, but 938 → 466 fps on a dedicated GPU; opt-in with `UMICRAFT_SUBMIT_THREAD=1`) | Submit thread: hand the finished encoder to a thread that submits and presents; any later queue use waits for the pending submit, so order is kept. Measure CPU ms per frame. |
| P3-1c (H8) (**done for block animations**: frame + animation tick 0.70 → 0.39 ms, perf-log 2026-11-30; other per-frame writes (sky, overlays, entities) still use `write_buffer`, to move when measured) | One staging belt (`wgpu::util::StagingBelt`) for per-frame writes; large one-off textures staged in bands. |
| P3-1d (H5) (**done without a worker**: fill 4× cheaper, then changed chunks patched in instead of a new fill; RD 32 render CPU 5.64 → 2.34 ms, perf-log 2026-11-30. The worker is not needed for now: a full fill only runs when the camera changes section. Lifting the 24-chunk cap (fill 2.7 ms at 32) waits for an A/B on a quieter machine) | Cave graph on a worker over dense arrays around the camera; the frame uses the last result, new sections patched in. Lift the 24-chunk cap once it no longer costs the render thread. Regression test: same visible set as today on the cave fixture. |

### Phase 2 — Terrain memory model (needs an ADR)

| Step | Content |
|---|---|
| P3-2a (H3) | Section-relative 24-byte vertex: f32 section-relative position, u16 fixed-point UV, u16 layer, u16 light, u32 colour with shade and AO baked in; the normal goes (derived from the face when a shader needs it). Fixes F2 audit A3 for good. Unlike F2-3c, the position is not packed, so the vertex shader does no decode. Screenshot parity tests must stay green. |
| P3-2b (H1) (**done**, ADR-0104: render CPU RD 32 6.45 → 4.95 ms) | Vertex arena: pages of 64 MiB (measure 64 vs 256), a free list, ranges rounded up to 256 vertices; translucent quads in an arena of their own with their sorted indices. Replaces the buffer per column. Unit tests: alloc/free/trim, fragmentation after a long travel. |
| P3-2c (H2, H6) (**done**, ADR-0104: 6 300 → 124 terrain calls at RD 32, render CPU 4.74 → 3.53 ms; resident sections dense by column not done) | Draws: per-section `DrawIndexedIndirectArgs` with the section slot as `first_instance` (origin read from an instance buffer); one `multi_draw_indexed_indirect` per (page, distance band) when the adapter has `MULTI_DRAW_INDIRECT`; a plain loop over the same list otherwise. Resident sections dense by column. Measure draws/frame and CPU ms with P3-0b `section-draws`. |

### Phase 3 — GPU occlusion culling (H4)

| Step | Content |
|---|---|
| P3-3a | Box raster test: after phase 1, draw each untested section's box (grown by a block) against phase 1's depth with forced early depth; the fragment marks the box seen and sets its phase 2 instance count to 1. Boxes near the camera or covering a large share of the screen count as seen. |
| P3-3b | Hi-Z compute path where compute + `R32Float` storage textures exist: conservative min-downsample of phase 1's depth, one thread per box. |
| P3-3c | Setting "GPU culling" (default decided by P3-0b on this machine), off on adapters without indirect draws. Parity: screenshots identical with culling on and off. |

### Phase 4 — Remaining F2 items Horizon confirms are worth it

| Step | Content |
|---|---|
| P3-4a | Mesh scratch reuse (F2-4d recycling not done): result buffers sent back to the worker pool. |
| P3-4b | Block entities: frustum culling and re-mesh only on state change (F2-5c, not done). |
| P3-4c (**done**: 2 ms per frame, RD 32 start view 10.3 → 8.5 s, ADR-0063 update) | Upload budget in time or bytes per second instead of a fixed 1 MiB per frame, so a slow frame does not slow loading (RD 32 start view: 27.5 s, phase 0). Exposed in Video Settings. |

## Order

0 → 1 → 2 → 3 → 4. Phase 0 first: without RD 16/32 numbers we cannot tell
which of phase 2 or 3 gives more on this GPU. Phase 3 needs phase 2 (the
indirect draws carry the instance counts it writes).

## Not in scope

- Changing what the player sees (same rule as F2).
- Greedy meshing (see F2 "Not in scope").
- Distant-terrain LOD.

# ADR-0103: Opaque terrain quads grouped by facing, the groups facing away skipped

Status: accepted (2026-11-30)
Deciders: project owner
Related: perf 3 plan (`docs/tasks/perf3/README.md`, step P3-2f), ADR-0062
(section visibility), ADR-0058 (F2)

## Context

Before phase 2 of perf 3 the flight bench was given per-pass GPU times and
vertex counts. On the development laptop (Intel RPL-P, Mesa) the opaque
terrain pass is 88 % of the GPU time at render distance 32 and follows the
number of opaque vertices (about 2.9 ns each), not the pixels (16x fewer:
−6 %) nor the draw calls (twice as many: no change). About half the opaque
quads face away from the camera: the back-face cull drops their triangles,
but only after the vertex shader ran on them.

The plan's phase 2 started with the arena and multi-draw, which cut draw
calls; on this GPU that would not move the frame time.

## Decision

* The mesher classifies every opaque quad once, on its worker thread
  (`umicraft_mesh::facing::quad_facing`, stored in `Mesh::opaque_facings`):
  one of the six faces when the quad lies on an axis plane, from its winding
  (counter-clockwise front, as the pipelines cull), else "any".
* On upload the opaque pass is ordered group (solid, cutout), then facing,
  then section (`chunk_pass::split_sections`, a counting sort), and keeps per
  facing and section the plane of the quad nearest the back side.
* A frame draws a facing of a section only when the eye is past that plane
  (`PassQuads::faces`). A quad skipped this way would have been back-face
  culled by the GPU, so the picture cannot change; a test compares frames
  pixel for pixel with the culling on and off from four sides, and a property
  test checks that no quad facing a random eye is left out.
* The translucent pass is not reordered: its quads blend in the order they
  were meshed.
* `Renderer::set_face_culling` turns it off for comparison;
  `--bench-ab face-culling` measures it.

## Consequences

* Flight, pipelined, 1280x720 (`docs/perf-log.md`, 2026-11-30): opaque
  vertices −44 % at RD 32 (6.73 M → 3.80 M); frame rate RD 16 166 → 217 fps,
  RD 32 45.7 → 71 fps. A/B at RD 16: +1.25 ± 0.04 ms per frame without it.
* About four times more draw calls (RD 32: 1 335 → 5 320 opaque) and
  +0.8 ms of render-thread CPU at RD 32 (2.4 → 3.1 ms), from collecting and
  encoding the extra runs. On this GPU-bound machine that is far below the
  7.7 ms of GPU saved; on a CPU-bound machine it is a cost that multi-draw
  (P3-2c) removes, so P3-2c stays in the plan for that reason.
* Mesh upload: the sort costs about 26 µs more per column than the
  solid/cutout split alone; within the run-to-run noise of `upload_mesh`.

## Update 2026-11-30: judged from the eye's cell, runs cached

A facing is now skipped only when the whole 16³ cell holding the eye is
behind its plane (`EyeBox`), not just the eye point. The runs of a chunk then
depend only on that cell, the chunk's visible sections and the cutout epoch,
so each mesh slot keeps its last runs and reuses them while those hold: at
RD 32 collecting the opaque runs went from 0.94 to 0.12 ms per frame, for
0.05 % more vertices.

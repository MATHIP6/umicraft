# ADR-0102: Frames submitted and presented on a thread of their own

Status: accepted (2026-11-30), default on pending a measurement on a dedicated GPU
Deciders: project owner
Related: perf 3 plan (`docs/tasks/perf3/README.md`, step P3-1b)

## Context

wgpu validates and encodes a frame's passes in `CommandEncoder::finish`, not
while they are recorded. With `submit` and `present`, that work took 0.8 ms of
the render thread at render distance 8 and 1.2 to 2.2 ms at 32 on the
development laptop (Intel RPL-P, Mesa). Horizon hands its finished encoder to a
submit thread (`docs/sources.md`); we take that design, not its code.

## Decision

* `renderer/submit.rs` wraps the queue in a `SubmitQueue`. At the end of a frame
  the renderer sends one `Job` (encoder, surface texture, window) to the thread
  `umicraft-submit`, which runs `finish`, `submit`, `pre_present_notify` and
  `present`, then reports its timings and submission index.
* **Order is kept by waiting, not by tracking**: every use of the queue through
  `Deref` (writes, copies, another submit) first waits until the frame in flight
  has landed. Only one frame is ever in flight on the thread, so the render
  thread overlaps the submit with the next frame's game work and its GPU
  timings, never with its own queue writes.
* The next frame takes the landing before it acquires a surface texture: GPU
  timer readback, presentation time and frame pacing use it one frame late.
  A screenshot capture submits, reads back, then presents in a second job.
* `UMICRAFT_SUBMIT_THREAD=0` turns the thread off; a thread that cannot spawn or
  panics also falls back to running jobs on the caller.

## Consequences

* Render-thread CPU per frame (bench-flight, pipelined, 1280x720): RD 8
  0.92 → 0.25 ms, RD 16 2.28 → 1.02 ms, RD 32 7.63 → 5.69 ms.
* No frame-rate gain on this laptop, which is GPU-bound at every render distance
  (even at 320x180). The 1 % low at RD 8 was lower with the thread in both runs
  (342 → 261 and 279 → 230 fps): the hand-off adds a wake-up of a second thread.
  When the GPU is waited every frame (serial mode) the frame is slower
  (RD 8: 3.45 → 5.09 ms), because nothing overlaps the hand-off.
* Kept on by default because the gain is CPU time the game thread gets back on
  machines that are CPU-bound (a dedicated GPU). To be confirmed there with
  `--bench-flight --bench-pipelined`, with and without `UMICRAFT_SUBMIT_THREAD=0`;
  if no gain shows, the default goes to off.

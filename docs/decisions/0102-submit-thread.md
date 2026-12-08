# ADR-0102: Frames submitted and presented on a thread of their own

Status: accepted (2026-11-30); default **off** since a dedicated-GPU measurement the same day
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
* The owner played with and without `UMICRAFT_SUBMIT_THREAD=0` on the
  integrated-GPU laptop and saw no difference: no gain, and no stall from a
  queue use waiting on a blocking present.
* A CPU-bound case cannot be reproduced here: even at render distance 4 and
  320x180 the GPU (0.57 ms) is slower than the bench's render CPU (0.30 ms
  off, 0.12 ms on), because the bench has no game tick, HUD or entities. FPS
  and 1 % lows at ~1 400 fps were within run-to-run noise.
* **Kept on by default** (owner, 2026-11-30): the gain is CPU time the frame
  gets back where the CPU sets the frame rate, which is the case of players
  with a dedicated GPU; none is available to measure it, and nothing was lost
  on the machine that was. A player report of worse frame pacing with the
  thread on is the trigger to revisit; `UMICRAFT_SUBMIT_THREAD=0` is the
  workaround meanwhile.

## Update 2026-11-30: off by default

A colleague of the owner ran the flight bench on a machine with a dedicated
GPU, with and without the thread: **466 fps with it, 938 fps without**. There
the frame is short and CPU-bound, and the thread costs about 1 ms per frame
instead of saving one: every queue use waits for the frame in flight, and the
first ones come early in the next frame, so almost nothing overlaps while
each frame pays the hand-off to the other thread and back.

* The default is now off; `UMICRAFT_SUBMIT_THREAD=1` turns it on to measure.
* A thread that helps would need the frame's writes not to wait: every
  per-frame `write_buffer`/`write_texture` recorded into the frame encoder
  (the staging belt of P3-1c, extended), so the render thread never touches
  the queue while the previous frame is being submitted. Not planned until
  that is done and measured on a dedicated GPU again.

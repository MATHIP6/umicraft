# Threading model (target, spec §5.3)

Authoritative shape comes from the spec; this file tracks what exists per milestone.

Rules (restated):

1. Render/game threads never block on I/O, mods, or meshing.
2. All cross-thread communication uses bounded channels or snapshot buffers —
   no shared locks on hot paths.
3. Every cross-thread boundary is documented here as it is introduced.

## Current state (M6 + T1 biome tints)

| Thread | Owns | Talks to |
|---|---|---|
| Main/render thread (winit in windowed play) | Window, wgpu submission, the camera, the overlay, the UI frame and input translation, the sky/fog environment, the transparent draw order, the `WorldView` (camera interpolation, chunk queue, mesh pool, revision-tracked HUD double-buffer), and the one-time official resource load | Game thread via bounded frame and chunk channels + lock-free `AtomicLookSlot`; mesh pool via lock-free bounded MPMC job/result channels |
| **Game thread** | `umicraft_world::World`, `umicraft_game::GameState`, the 20 Hz tick, the HUD state | Network thread and render thread via bounded channels (events in, frames and chunk snapshots out) and lock-free `AtomicLookSlot` |
| Network thread (`umicraft-net`) | Tokio current-thread runtime, `Connection`, `PlaySession` and the `drive` loop (ADR-0010), the keepalive answers, 64B-aligned `SessionCounters` | Game thread via a bounded inbox of events; game thread via a bounded queue of serverbound commands |
| Mesh workers (`1..=8`, `umicraft-mesh-N`) | CPU meshing of immutable `ChunkSnapshot`s, with a shared immutable `ModelMeshContext` (models, atlas layout and the optional `BiomeTints` table) when the official resources loaded | Lock-free `crossbeam_channel::bounded(512)` MPMC job and result queues + `CachePadded` atomic telemetry counters |
| Audio threads (`umicraft-audio`, `umicraft-audio-decode`, cpal device) | Sound index, PCM cache, 20 Hz sound tick, Ogg Vorbis background music stream decoder, and lock-free realtime cpal mixer | Game and render threads via bounded `sync_channel(256)` (`try_send` drop-on-full) |
| Background I/O workers (`texture-fetch`, `umicraft-ping`, `umicraft-pack`, `umicraft-screenshot`) | Concurrent HTTP skin/cape downloads (`JoinSet` cap 6), server list pings (`JoinSet` cap 5), verified server resource pack downloads, and offloaded PNG screenshot encoding | Render and game threads via bounded channels |

### Mod events (ADR-0086, F3.3, F3.5)

The game thread owns its own mod `EventBus` (built per session, moved in through
`Session::start`), the network thread another (also per session, inside its
`PacketFilter`) and the render thread a third (built at startup); none is shared, so
dispatch takes no lock. Packets injected by mods cross a bounded queue of 64
(`PacketOutbox`, any thread → network thread) that the play loop drains after each turn;
a full queue answers `BUSY` to the mod. The game thread lends its world to the mods'
queries (`with_world`) only while it runs their callbacks, so a query never crosses
a thread and takes no lock (F3.6). Intercept handlers of external mods run on the
dispatching thread under a 1 ms budget; observe-only events go to one worker per mod,
`umicraft-mod-<id>`, through a bounded queue of 256 that drops (and counts) when full.
Exit order: drop the session (joins the game and network threads), drop the render bus, only then
`ExternalMods::shutdown` (quiescence rule). See `docs/modding/events.md`.

The game thread is the only owner of the world: the render thread never
mutates a chunk, and the collision solver never takes a lock (spec §5.3,
ADR-0005).

### Network boundary

- `umicraft-client::network::spawn` starts one std thread named
  `umicraft-net` with a Tokio current-thread runtime. All socket I/O and
  packet framing stay on that runtime; no other thread ever awaits I/O.
- After the login the thread hands the connection to
  `umicraft_net::play::drive`, the one play loop shared with the headless
  binary and the testkit (ADR-0010). `PlaySession` decodes the packets
  without I/O; `drive` writes its replies and the commands.
- Decoded `PlayEvent`s cross the bounded `sync_channel(256)` inbox of the
  game thread; a failure or a kick crosses it once as
  `GameEvent::Disconnected`. Chunk and bulk payloads are boxed; the queue bounds the queued
  world data at roughly 25 MiB worst case. When the inbox is full, the
  network thread blocks in `send` and TCP backpressure slows the server —
  memory never grows without bound.
- The serverbound packets the game thread produces cross a bounded
  `tokio::sync::mpsc` queue of 64 wire packets (game thread → network
  thread). The game thread reserves a slot with `try_reserve` before it
  converts a `ClientCommand` into its packet: a full queue keeps the command
  for the next tick instead of blocking the simulation. The input
  packet and the position report are *coalesced* — only the newest one of
  each is kept — because a backlog of them would burst on the socket, and the
  1.8 server counts the packets of a player (PandaSpigot kicks above 500
  packets in seven seconds). The commands that keep their order (the
  acknowledgement of a placement, the dig, the placement, the chat) are never
  dropped.
- `drive` selects between the socket read and the command queue, so a
  command is written even while the server is silent. Only those two
  cancel-safe futures race; every write (a keepalive answer, the entry
  packets, a command) happens after the `select!` released the connection,
  so a write is never cut in half by the other branch. Keepalives are
  answered there and never reach the game thread.
- `SessionCounters` (atomics: packets received and sent, keepalives
  answered) are written by the network thread and read by the overlay and
  the headless report; they take no lock.

### Game thread boundary

- The game thread owns the `World` and the `GameState`. It applies the
  world packets, runs the 20 Hz tick, and publishes the results.
- Two bounded channels leave the game thread:
  - the **frames** (`sync_channel(32)`): the interpolated camera state, the
    signed world time and dimension, the HUD state and the session statistics.
    The render thread polls them with `try_recv`; the game thread publishes
    them with `try_send`, so a full queue drops the message instead of stalling
    the simulation (the HUD is published again when the last one was accepted,
    so a change is not lost).
  - the **chunk snapshots** (`sync_channel(64)`): the columns whose geometry
    changed. A snapshot that does not fit stays in the dirty set of the game
    thread and is derived again on a later tick, so the game thread never
    blocks on the renderer.
- The render thread interpolates between the two newest frames (GAM-8): it
  shows the simulation one tick behind and blends the two states with the
  fraction of a tick that elapsed since the newest one.
- The window and the screenshot path read both channels through one
  `WorldView::sync` per frame (ADR-0013): it applies the frames, queues the
  snapshots (a newer snapshot of a waiting chunk replaces it), uploads the
  finished meshes and hands waiting chunks to the workers. It never blocks.

### Clock and environment boundary (M6)

- `Time Update` (0x03) is decoded on the network thread and delivered as
  `PlayEvent::TimeUpdate` through the existing bounded inbox. The game thread
  owns the signed `world_time` (a negative value means the server froze the
  cycle) and the current dimension; it never advances the clock locally.
- Each published frame carries `world_time` and `dimension` next to the
  interpolated camera state. The render thread keeps the newest values in
  the `WorldView` and builds one `RenderEnvironment` per frame with the same
  interpolation fraction the camera uses, then calls
  `Renderer::set_environment` once before rendering. The render thread never
  waits on the game thread for the clock.
- The renderer derives the sky pass, clear colour, fog and lightmap from that
  environment. Transparent ordering is render-thread state only: opaque chunks
  are submitted first, then each transparent half farthest-first by squared
  camera distance with `ChunkPos` as the deterministic tie-break. The sort uses
  one reused `Vec`; it is not a channel and takes no lock.

### Input boundary

- The render thread (or the headless script) sends `InputUpdate` messages over
  a dedicated lock-free `crossbeam_channel::bounded(512)` queue (`Session::inputs`)
  completely decoupled from network events. This eliminates head-of-line blocking:
  heavy packet floods (chunk streaming, entity bursts in PvP) never delay or drop
  player inputs.
- The game thread drains `inputs` with priority before network events. When waiting
  between ticks, it uses `crossbeam_channel::select!` with an input receiver branch,
  waking up in sub-microsecond time as soon as a key or mouse click arrives rather
  than sleeping until the next 50 ms tick.
- Physical mouse clicks and keyboard state changes call `publish_input()` immediately,
  transmitting actions in sub-millisecond time rather than buffering them until the
  next redraw.
- The render thread applies raw mouse movement deltas directly to the active camera
  via `WorldView::apply_look_delta` on the current frame. This eliminates the 1-frame
  roundtrip latency formerly required for the game thread to echo angles back through
  `AtomicLookSlot`, achieving true 0-frame mouse look latency for competitive PvP.
  Once the mouse moved, the window owns the view angles and ignores the look of the
  tick frames, so a server placement (packet 0x08) reaches it as
  `RenderEvent::Teleport`. That event is a `try_send` on the frame queue and is
  dropped when the queue is full (a teleport comes with a burst of chunks and
  entities), so every `Frame` also carries the placement count of the game thread:
  a count the window has not seen makes it snap to the look of the local body, as the
  lost event would have. Without it the camera kept the old look while the physics
  walked with the server's, and "forward" moved the player backwards on screen.
- The game thread owns the authoritative view angles and simulation: the look deltas
  are applied to its yaw and pitch, and server corrections overwrite them. Between two
  20 Hz ticks, mouse look updates are published into a 64-byte aligned, lock-free
  single-producer/single-consumer seqlock (`AtomicLookSlot`) and consumed by
  `WorldView::sync` without taking any `Mutex`. When no mouse movement happened
  since the previous frame, the render thread checks the sequence counter with
  read-only atomic loads without dirtying the cache line.
- Full input latency metrics (`InputLatencyMetrics`: input processing time, queue latency,
  input-to-frame latency, swapchain presentation timing) are tracked in microseconds
  and surfaced live on the F3 overlay.

### UI boundary (M4)

- `umicraft-ui` is backend-agnostic: it owns no thread, no GPU resource and no
  I/O. The render thread builds one UI frame per rendered frame from the winit
  events (or the headless script), then hands the resulting `DrawList` to
  `umicraft-render` before the GPU submission.
- The UI never reads or mutates the world. It sees only the render snapshot
  (HUD state, frame statistics) and its own input, so it cannot block the game,
  network or mesh threads.
- The 1.8 font atlas is loaded once from the user's client jar when it is
  available; the original 3×5 fallback is used otherwise. The loader takes the
  version JSON, verifies the client jar, reads
  `assets/minecraft/textures/font/ascii.png` and decodes it. The atlas is
  immutable after load; a rejected atlas is retried once with the fallback
  before the renderer is allowed to fail.
- Opening the F2 screen clears game input, closes chat, releases the cursor
  grab and routes keyboard, text/IME, mouse buttons, wheel and modifier events
  to `UiInput`. The cursor position is tracked even while the UI is closed so
  the first click lands at the physical pointer. Closing the UI leaves the
  cursor uncaptured until the player clicks the game again.
- The windowed F2 screen and the headless `--ui-demo` drive the same pure
  `debug_screen`; the demo uses the same `UiInput` events and reads its state
  through the screen accessors. The draw list is the only output they share
  with the renderer. `--ui-demo --screenshot` reuses the same final draw list
  on the offscreen renderer.

### Official asset and model boundary (M5)

- The official resources are loaded once per process, on the main thread,
  before any mesh worker or renderer mesh exists. `ModelResources::load` first
  resolves and verifies the user's 1.8.8 client jar, reads the blockstates,
  block models and block/item textures in one bulk pass into an in-memory
  `ClientResources`, builds the immutable `BlockModelSet` from `definitions()`
  and the atlas, and wraps a `ModelMeshContext` in an `Arc`. The same bulk pass
  decodes the two optional 256×256 biome colormaps, and the main thread samples
  them into the immutable `BiomeTints` table placed in that context.
- `TerrainTextures::load` runs once on the main thread, in `App::new` for the
  window and before the renderer in screenshot mode: it picks the official
  set (the atlas and the `Arc<ModelMeshContext>`) or the procedural set. The
  load is start-up work only: no frame, tick or worker ever reads the jar or
  touches the disk for assets.
- `TerrainTextures::install` binds the set's texture array on the renderer
  once the renderer exists. A rejected official array (for example a low
  adapter limit) logs one warning and installs the procedural set as a whole.
  The resulting `InstalledTerrain` is the only source of the `TerrainMesher`,
  and `MeshPool::new` requires it, so the pool is created after the array is
  bound and its workers can never write layers of another array (ADR-0012).
  The window creates its pool together with its renderer; snapshots that
  arrive earlier wait in its queue.
- Workers share one cloned `TerrainMesher`. The official mesher holds only
  immutable model quads, the atlas layout and the optional immutable
  `BiomeTints` table, so every worker reads it without a lock and no job
  mutates shared model or tint data. The colormap PNGs are dropped after
  sampling; only the 40-entry table is retained.
- `--block-demo` stays on the main thread: it builds the synthetic columns,
  meshes one `ChunkSnapshot::from_columns` synchronously with
  `mesh_chunk_with_models`, prints the report, and only then creates the
  offscreen renderer when `--screenshot` is present. Without the flag it never
  touches the GPU; with it, the demo installs the official set like the window
  and fails with a typed error instead of falling back.

### World and mesh boundary

- `World` and all block mutation stay on the game thread. Columns are
  `Arc<ChunkColumn>` and updates are copy-on-write, so a worker never
  observes a half-applied column.
- A dirty column is snapshotted as a 3×3 `ChunkSnapshot` of `Arc` clones
  before it leaves the game thread. Snapshot capture is the only game
  thread work; the 16×256×16 meshing scan, model-quad emission and texture
  layer assignment stay on workers.
- Jobs and results use lock-free MPMC bounded queues (`crossbeam_channel::bounded(512)`).
  Jobs are submitted with `try_send`. If the queue is full, the chunk is put
  back on the render thread's waiting list and retried on a later frame; the
  render thread never waits for a worker.
- Workers receive jobs directly from their cloned lock-free MPMC `Receiver`
  without any `Mutex` contention. All per-pool telemetry counters (`PoolCounters`)
  are wrapped in `umicraft_core::CachePadded` (`#[repr(align(64))]`) to prevent
  false sharing across CPU cores.
- Every job carries the `WorldView`'s world generation, which a `Reset`
  increments. A result of an older generation is discarded, so a mesh of a
  replaced world that was still being built is never drawn in the new one.

### Audio boundary (P11-A)

- `umicraft-audio::thread::spawn` starts one std thread named `umicraft-audio`.
  It owns the `Engine` (sound index, PCM cache, source limits, delayed sounds,
  category volumes, the listener) and the backend. The backend is built on that
  thread because audio streams are often not `Send`.
- The game and render threads hold only an `AudioHandle`: a cloneable
  `SyncSender` of `AudioMessage`s over `sync_channel(256)`. Every call is a
  `try_send`; a full or closed queue **drops the message and counts it**
  (`AudioHandle::dropped`), so a stuck audio device can never stall the
  simulation or a frame. The listener and volume messages are repeated by the
  caller, so a dropped one is superseded.
- The audio thread drains the queue with `recv_timeout` and runs a 20 Hz tick
  (`SoundManager.updateAllSounds`): it frees finished sources and starts the
  sounds whose delay is over. A missed tick is skipped, not replayed.
- The device callback runs on a third, realtime thread owned by cpal. The audio
  thread hands it voices through a bounded `sync_channel(64)` (`try_send`) and
  reads how many ended from two atomics; the callback never takes a lock and
  does not allocate (the voice list is reserved up front, a voice that does not
  fit is dropped). The PCM is `Arc`-shared, so no sample data is copied between
  threads.
- File reads and Ogg decoding of effects happen only on the audio thread, on a
  cache miss. Streamed entries (music) are decoded on a fourth thread,
  `umicraft-audio-decode`, started on the first track (ADR-0052): the audio thread
  reads the bytes, sends them over a channel and polls the result with
  `try_recv` on its tick, so a 3-minute track never delays an effect.
- Music state crosses threads as atomics only: `MusicActivity` (two counters,
  `AudioHandle::music_playing`) tells the render thread whether its track is in
  flight; `AudioMessage::StopMusic` is another `try_send`. The render thread
  runs `MusicTicker` at 20 Hz (`audio_bridge::music`).
- Looping sounds (rolling minecarts, ADR-0092) are declarative: each frame
  carries the loops the game wants heard, and `audio_bridge::loops::LoopSync`
  sends `AudioMessage::Loop` for a new or changed one and `EndLoop` for one
  that left the list. A dropped message is not remembered, so it is sent again
  next frame. The audio thread recomputes their gains on its 20 Hz tick; the
  mixer gets them through the same command queue as new voices.
- Measured (`tests/stall_latency.rs`): with a loader and a backend that sleep
  40 ms per operation, the game thread (20 Hz) and the render thread (60 fps)
  see p99 about 9 us and max about 27 us per call (release); the queue overflows
  and drops instead of waiting. Numbers in `docs/perf-log.md`.
- The crate depends on neither `umicraft-game` nor `umicraft-net`: callers
  translate their events into `SoundRequest`s.

### Audio bridge in the client (P11-E)

- **Cues cross the thread boundary as their own event.** Once per tick the
  game thread calls `GameState::drain_sound_cues()` (`publish_sounds`) and, when
  the list is not empty, `try_send`s `RenderEvent::Sounds(Vec<SoundCue>)` on the
  frame queue. It is not part of `Frame`, because a full frame queue skips
  frames and a footstep should not vanish with one. If the event does not fit
  either, the cues are dropped; the game thread never waits.
- The render thread's `WorldView` collects the cues (`take_sounds`); the window
  takes them once per frame, turns each into a `SoundRequest`
  (`audio_bridge::cues`) and calls `AudioHandle::play` (a `try_send`). The
  listener is rebuilt from the interpolated camera every frame
  (`audio_bridge::listener`), so the pan follows the mouse look.
- The window owns the `AudioBridge` (and with it the `AudioThread`). It is
  created at start-up: the asset index, `sounds.json` (about 38 KB) and the
  options are read there, once, before the first frame; no `.ogg` is read on
  the render thread (the audio thread loads and decodes on a cache miss).
- Menu clicks: `Ui` counts the presses of enabled buttons and of sliders
  (`take_button_presses`); the window plays `gui.button.press` after the UI
  frame. Volumes: `VolumeSync` sends the sliders that changed once per frame
  (a dropped message is retried on the next frame).
- Without a bridge (`--no-audio`, no downloaded assets, headless, tests) there
  is no audio thread and every call returns at once.

### Current deviations from the target model

- Lighting workers, asset/IO pool and mod workers do not exist
  yet. Add each to this table when introduced.
- The player inventory is not received in M3: the 1.8 protocol only sends it
  with the window packets, which belong to M9. The client therefore knows
  the held item only from `Entity Equipment` (0x04) and the HUD shows the
  item of the selected slot.

## History

- M1: one Tokio runtime inside `Connection` owned all TCP I/O; higher layers
  awaited sequentially. `umicraft-testkit` fake servers ran as extra tasks on
  the test runtime; capture observation state was mutex-guarded at assertion
  time (cold path). Capture writing accumulated in memory and saved once.
- M2: dedicated network thread + bounded event channel; bounded mesh
  job/result queues with snapshot-based workers; offscreen screenshot path
  shares the GPU pipelines with the window path.
- M3: the world and the player state moved onto a game thread with a fixed
  20 Hz tick; the render thread only receives snapshots; the headless mode
  drives the same game thread as the windowed client.
- M4: the pure `umicraft-ui` crate implements layout, focus, hit testing,
  widgets, the text field/list/button debug screen, the 1.8 font atlas and the
  draw list. The renderer gained a UI pass; the client builds the frame and
  translates winit input on the render thread. The font is loaded from the
  user's installation at startup and uploaded once, with the original fallback
  on every failure. `--ui-demo` drives the same screen without a server or
  GPU, and its screenshot path reuses the offscreen renderer.
- M5: the main thread loads the verified 1.8.8 client jar once before the pool
  and renderer, builds the immutable model set and atlas, and gives workers an
  `Arc<ModelMeshContext>`. Windowed and screenshot meshing switch to
  `mesh_chunk_with_models` as a unit with the atlas upload; a rejected atlas
  drops the bundle and rebuilds the pool without it. `--block-demo` meshes the
  synthetic acceptance scene synchronously and needs no server, and reaches
  the GPU only when a screenshot is requested.
- M6: the game thread stores the signed `Time Update` clock and dimension and
  publishes them in the frame channel. The render thread turns them into one
  `RenderEnvironment` per frame for the sky/fog/lightmap, and draws opaque
  terrain before a farthest-first transparent pass. Mesh workers now sample
  the world light nibbles and bake per-vertex smooth light/AO; the render
  thread still only owns uploaded meshes and the transparent order.
- T1 (post-M6 biome tints): the main-thread resource load also decodes the two
  optional colormaps and pre-samples the immutable 40-entry `BiomeTints` table
  into the shared `ModelMeshContext`. Workers average the 3×3 biome colours per
  tinted block and write the result into the new 44-byte vertex; the render
  thread uploads the same vertex layout. No new thread or channel was added,
  and the table is immutable so the workers still take no lock.
- ADR-0010 (play session): the client's own play loop was replaced by
  `umicraft_net::play::drive`, shared with the headless binary and the
  testkit. No thread or channel was added; the command queue now carries wire
  packets, and the loop writes only outside its `select!`.
- ADR-0012 (terrain textures): the texture array and the mesher are chosen
  and installed together; the window's mesh pool is now created with its
  renderer instead of being rebuilt after a rejected atlas. No thread or
  channel was added.
- ADR-0013 (world view): the window and the screenshot path share one
  `WorldView`; mesh jobs carry a world generation so a reset drops the meshes
  still in flight. No thread or channel was added.

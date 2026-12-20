# 0109. Server-driven sprint modifier, vanilla connection limits, world ids

Status: accepted (owner request, 2026-12-20).

## Context

Anti-cheats that replay the 1.8.9 client (GrimAC among them) predict the sprint
speed from the sprint *modifier* of the movement speed attribute, which the server
can take away. Umicraft's movement read the local sprint flag instead, so W-taps at
real ping could be flagged.
A few connection details also differed from the 1.8.9 client: a `Set Compression`
threshold of 0, no read or connect timeout, and chunk payloads longer than their mask
were refused. Separately, a `Reset` the full render queue refused left the previous
world's meshes on screen.

## Decision

- **Sprint modifier** (`physics::Player::sprint_modifier`): the movement speed
  reads it, not `Player::sprinting`. `set_sprinting` sets both, as
  `EntityLivingBase.setSprinting` does; the server's `Entity Properties` for the
  local player replaces it (`NetHandlerPlayClient.handleEntityProperties`,
  MC-69459, `movement::lists_sprint_modifier`), and the local player's metadata
  sets only the flag (`Entity.isSprinting` reads data watcher flag 3). With the
  keys held, the next tick starts the sprint again and puts the modifier back.
- **Compression**: a threshold of 0 compresses every packet; only a negative
  threshold turns compression off (`NetworkManager.setCompressionTreshold`,
  `NettyCompressionEncoder`).
- **Timeouts**: the read fails with `NetError::TimedOut` after 30 s without bytes
  from the server (`ReadTimeoutHandler(30)`), counted from the last bytes received,
  so restarting a dropped read does not reset it. A TCP connect gives up after 30 s
  (netty's default connect timeout). The disconnected screen shows
  `disconnect.timeout`.
- **Chunk payloads** longer than the mask announces are accepted and the extra
  bytes ignored (`Chunk.fillChunk` reads only what the mask names). Shorter ones
  are still refused.
- **World ids**: every `Join Game` and every change of dimension takes a new,
  growing id (`messages::next_world_id`). `Reset`, every `Frame` and every
  `ChunkEvent` carry it; `WorldView` replaces its meshes when a newer id arrives and
  drops data of an older one.

## Consequences

- `RenderEvent::Reset` now carries the world id; demos and tests that never join use id 0.
- The sprint speed now follows the server: a server that never sends the sprint
  modifier after a `Stop Sprinting` gives walking speed until the sprint starts
  again, as in vanilla.
- A server that stays silent for 30 s now ends the session (vanilla behaviour); before,
  Umicraft waited forever.

# Backlog

Known work that is not part of a milestone in progress: gaps found while
fixing something else, follow-ups of the architecture review of 2026-10-24,
and risks that need a decision. Each entry says what is wrong, where, and the
reference to follow. Move an entry into a milestone or a task card when it is
picked up, and delete it when it is done.

## Rendering

- **Barrier particle:** `ParticleKind::Barrier` is requested around a creative
  player but `create` (`crates/umicraft-game/src/particles/behaviours/mod.rs`)
  has no factory for it, so barrier blocks show no marker
  (MCP `Barrier.Factory`, registered in `EffectRenderer`).
- **Boss effects:** the boss-bar darkening of the sky, fog and lightmap is
  missing, and so are the boss and end-credits music.
- **Water fog:** Respiration and Aqua Affinity do not thin it
  (`crates/umicraft-render/src/fog/mod.rs`).
- **Boat splash particles** are left out (`crates/umicraft-game/src/entity/boat.rs`).

## Game logic

### Pick block and placement gaps

- **Pick block:** picking an entity (creative) and `Ctrl` + pick block (copy of
  the block entity NBT) are missing (`crates/umicraft-game/src/pick.rs`).
- **Placement prediction:** plants, rails, buttons, levers, doors, beds, signs
  and redstone wait for the server's answer (ADR-0077, `Rule::Unmodelled` in
  `crates/umicraft-game/src/placement.rs`), which shows at a high ping.

## Performance (spec §7, ahead of M14)

- **Each column is meshed about twice while a world loads,** because a new
  column dirties its loaded neighbours. Delaying the mesh until the four
  neighbours are loaded would roughly halve the work.
- The world benchmarks of 2026-10-24 were taken on a loaded machine
  (`docs/perf-log.md`); measure them again on an idle one.

## Robustness and tests

- **CI coverage:** CI tests the client on Linux only (the launcher
  also on Windows) and does not run the GPU tests,
  `cargo doc -D warnings` or a live Paper server.

## Architecture

- **Only the config store of `umicraft-core` is used** (by the options of M10). The service registry and the
  event bus wait for a second implementation of a service (ADR-0005 defers
  them to M15); the seams created by ADR-0010 to ADR-0013 are the candidates.

## Chat, HUD and options (left by M10)

- **Not run against a live server:** the chat, the tab completion, the
  scoreboard, the titles and the options screen are covered by unit tests and
  `--hud-demo` only. Run a session on Paper or PandaSpigot 1.8.8, including a
  `/scoreboard`, a `/title` and a Wither.
- **Two fallback fonts:** the HUD overlay font
  (`crates/umicraft-render/src/font.rs`) and the UI fallback font
  (`crates/umicraft-ui/src/text.rs`) have different glyph sets; the UI one still
  lacks `<` and `>`.
- **`--view-distance` has no "not given" state,** so a value of 8 cannot
  override a saved render distance.

## Decisions needed

### Code derived from the decompiled client (ADR-0001)
- **Risk:** ADR-0001 waived the clean-room rule. `crates/umicraft-model/src/registry.rs`,
  several tables (block shapes, materials, normal cubes) and many comments are
  derived from MCP and cite its method names. The code is published under
  MIT/Apache-2.0 on `origin`.
- **Needed before any public release:** a legal review (spec §3, rule 8), or a
  clean-room re-derivation of the derived parts.

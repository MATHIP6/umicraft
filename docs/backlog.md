# Backlog

Known work that is not part of a milestone in progress: gaps found while
fixing something else, follow-ups of the architecture review of 2026-10-24,
and risks that need a decision. Each entry says what is wrong, where, and the
reference to follow. Move an entry into a milestone or a task card when it is
picked up, and delete it when it is done.

## Rendering

- **End credits:** `Change Game State` 4 (the player leaves the End) is ignored,
  so there is no credits screen or music and the respawn request the server
  waits for is never sent.

## Game logic

### Clicks outside the world border

- A right click on a block outside the world border still sends its packet and
  predicts the placement; `PlayerControllerMP.onPlayerRightClick` ignores it
  (`click_block` in `crates/umicraft-game/src/item_use.rs`).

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

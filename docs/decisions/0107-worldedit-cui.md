# 0107. WorldEdit CUI: the server's selection drawn in the world

Status: accepted

## Context

Builders on a server with WorldEdit select regions blind. The server plugin can
describe the selection to the client on the `WECUI` plugin channel (issue #33). The
WorldEditCUI client mods are a feature reference only; nothing of them is copied
(spec §3).

## Decision

- **A built-in mod** `worldedit_cui`, off by default (ADR-0065).
- **Nothing is sent while it is off.** While it is on, the client sends `REGISTER`
  with `WECUI`, then `v|3` on `WECUI`, at every `Join Game` (a proxy changing server
  sends another one), or at once when the mod is switched on during a game. Nothing
  else is ever sent.
- **Protocol version 3**, the highest one of the server sources: every selector then
  uses its native messages. Multi-selection (`+` messages) is not spoken.
- **Pure protocol and geometry** in `umicraft-game::worldedit_cui`: parsing, the
  selection, and the line build. A bad message is a typed `CuiError`, logged once per
  session and dropped. `col` and `grid` messages are accepted and ignored: the look is
  the player's.
- **Limits.** A message is at most 1024 bytes, `x`/`z` are clamped to ±30 000 000, `y`
  to ±4096, radii to 1024, point numbers stay under 1024, a face has at most 16
  vertices. A grid has at most 128 lines per extent (it spaces them out), and a
  selection at most 16 384 segments, outline first.
- **Lines are rebuilt on change only**, on the game thread, and sent to the window as
  one shared list (`RenderEvent::Selection`), which the renderer uploads once.
- **Drawing** reuses the line pipeline of `outline.rs` in a layer of its own, with the
  mod's line width. "Visible through blocks" is a second pipeline whose depth test
  keeps only the hidden parts, at a quarter of the opacity.
- **Per world.** The selection is dropped on `Join Game`, on a respawn into another
  dimension, with the session, and by the clear key.
- **Keys** "hide/show selection" and "clear drawn selection" are unbound by default,
  which needed a `Binding::Unbound`.

## Consequences

- A world change that keeps the dimension and sends no new selection leaves the old
  one drawn until the server updates it or the player clears it.
- The wire format was read in the current sources of the server plugin, not in its
  1.8 branch (`docs/sources.md`), and no test against a real server with WorldEdit
  was run: that acceptance criterion of the issue stays open.

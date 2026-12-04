# ADR-0105: Better F3, a configurable debug screen

Status: accepted (2026-12-04)
Deciders: project owner
Related: issue 31, ADR-0036 (vanilla F3), ADR-0065 (built-in mods), ADR-0082
(F3 chords)

## Context

The vanilla 1.8 F3 screen is a fixed block of text. Players want to keep a few
lines, order and colour them, and read numbers it lacks, above all the 1 % low
FPS the client already measures (`FrameMetricsWindow`).

## Decision

* A built-in mod `better_f3`, off by default. With it off the client builds
  and draws the screen exactly as before (`DebugF3View::style` is `None`).
* The text stays in `umicraft_game::debug_f3`: one formatting function per
  group of lines, used both by the vanilla order (`modules::vanilla`) and by
  the modules (`ModularLines`).
* Modules: `version`, `fps`, `fps_lows`, `frame_time`, `coordinates`,
  `facing`, `speed`, `world`, `light_detail`, `entities`, `chunks`,
  `targeted_block`, `system`, `server`. `frame_time`, `speed` and
  `light_detail` start hidden.
* Reduced debug info also hides `speed`, `light_detail` and the dimension.
* Better F3 draws the chosen modules only: the Umicraft diagnostic lines of the
  right column (GPU and CPU time, draws, allocations, pacing ...) stay on the
  screen shown with the mod off.
* "Keep the vanilla order" gives the vanilla modules their vanilla rows and
  columns; the other modules follow, in the player's order and column.
* A new setting kind, an ordered list (`SettingKind::List`), saved as
  `[[mods.better_f3.settings.modules]]` tables. A row has the item id, shown,
  column and two colours. Unknown or repeated ids are dropped, a bad colour is
  replaced, missing items are appended; a value that is not such a list gives
  the defaults. Any mod can use it (the HUD editor dock does not show lists
  yet).
* The 1 % and 0.1 % lows, the mean and p99 frame times are those of the
  `FrameDistribution` the window already computes (refreshed every 500 ms),
  copied into `DebugF3Input`. They do not go through `ModContext`: the mod
  holds choices only and builds no text, so nothing there would read them.
* There is no TPS in the `server` module: the client has no estimate of the
  server's tick rate, only that of its own simulation.

## Consequences

* A new debug line belongs to a module, or to a new one: add it to
  `Module`, to the items of `mods/better_f3.rs` (a client test checks that both
  lists match) and to the two language files.
* Cost of a build: see `docs/perf-log.md` (2026-12-04).

# 0112. Scoreboard mod

Status: accepted (owner request, 2026-12-20).

## Context

Servers use the sidebar as a free-form panel and set the scores only to order the
lines, so the red numbers on the right carry no information. Players also want
the sidebar smaller (or larger) than the vanilla size, as in the usual PvP clients.

## Decision

- **A built-in visual mod, `scoreboard`** (off by default; on since ADR-0113), with two settings:
  `show_scores` (toggle, default off, so switching the mod on removes the numbers)
  and `scale` (slider `0.5..=2.0`, step `0.05`, default `1.0`).
- **The HUD draws the sidebar, not the mod.** The mod has no `hud()`; the client
  reads it every frame (`ModsRuntime::scoreboard`) into
  `umicraft_render::SidebarStyle` on `HudState::sidebar_style`, and
  `hud::gui::sidebar` honours it. The default `SidebarStyle` is the vanilla look,
  so the mod off is bit-exact with the existing layout.
- **Without scores** a row is as wide as its name: the `: score` part leaves the
  width maths, so the block narrows to the names and keeps its right edge.
- **Scale anchor.** The vanilla block hangs from the middle of the right edge
  (`height / 2 + lines * 9 / 3`, `width - 3`). The sidebar is laid out on a screen
  `scale` times smaller and drawn `scale` times larger, so it grows from that
  anchor and the margin scales with it. A scale that is not a positive number is
  drawn at `1.0`.
- **Not moved in the HUD editor.** The sidebar is not a `HudWidget`: its rows are
  styled server text with bands, which the generic widget renderer does not draw.
  Moving it is left for later.

- **Icon.** An original drawing (`assets/icons/scoreboard.svg`, like `close` and
  `cape`): a panel with a title, a separator and three rows, each a name line and
  a score dot, stroked at the width of the other icons. `Icon::Scoreboard` is
  appended to `Icon::ALL`, so the bitmaps of the earlier icons do not move.

## Consequences

- `HudState` gains `sidebar_style`; the HUD cache compares the whole state, so a
  change in the menu redraws at once.
- The mod changes only what the local player sees; nothing is sent to the server.

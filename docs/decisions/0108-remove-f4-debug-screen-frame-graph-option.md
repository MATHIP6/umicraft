# 0108. The F4 debug screen is removed; the frame graph is an option

Status: accepted (owner request, 2026-12-04). Amends ADR-0036 (P9-g) and ADR-0090.

## Context

F4 opened the Umicraft debug screen over the game (ADR-0036, P9-g). It is the
widget acceptance screen of `umicraft-ui`, not a tool players need, and the F3 screen
(with Better F3, ADR-0105) already shows the game's debug facts. The frame-time bar
graph was drawn in the bottom corner whenever the HUD showed (only F1 hid it): useful
while profiling, noise otherwise.

## Decision

- **F4 does nothing in the game.** `Screen::Debug` and its toggle are gone. F4 is no
  longer reserved and can be bound like F2 and F5–F12.
- **`DebugScreen` stays in `umicraft-ui`**: the UI demo and the widget acceptance
  tests still drive it outside the game.
- **The frame graph is a video option**, `[video.other] frame_graph` ("Frame Graph" on
  the Other page), **off by default**. F1 still hides it. While it is off the frame-time
  history is not recorded.

## Consequences

- Old `options.toml` files load unchanged (`serde(default)`): the graph is off.
- A `F4` binding in `options.toml` is now read instead of dropped.

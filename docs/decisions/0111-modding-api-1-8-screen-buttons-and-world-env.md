# ADR-0111 — Modding API 1.8: screen buttons and the world environment

Status: accepted (2026-12-15)

## Context

Besides the entity looks of ADR-0110, servers that speak AZ Launcher's PLSP channel
change two things on the client:

- **interface buttons** (`ui_component`): the achievements and statistics buttons of
  the game menu, and a cosmetics button and seven free buttons in the player's
  inventory, each a text the server chose that runs an action on a click;
- **the world environment** (`world_env`): the sky, the fog and the light of another
  dimension (overworld, Nether, End) over the world the player is in, for lobbies
  built in the overworld that should look like the End, for instance.

API 1.2 lets a mod put buttons in the mods menu only, declared during `init`, and no
API changes how the world is lit.

## Decision

API **1.8**, append-only as in ADR-0087. The exact types are frozen in
`docs/tasks/api-1.8/README.md`. Two host functions after `look_clear`, callable from
**any thread** and kept until changed, like the looks:

- `screen_button(me, slot, key, label)`: sets the button of `slot` (`UMI_SCREEN_*`:
  game menu achievements 0 and statistics 1, inventory cosmetics 2, inventory buttons
  3 to 9) to legacy `§` text `label` (at most 64 UTF-16 units) with the mod's `key`
  (1 to 64 bytes); an empty label gives the slot back. A click sends the existing
  `BUTTON_PRESSED` to that mod only, with `module` `@screen` (no module key may start
  with `@`) and the mod's `key`: no new event, and a 1.2 mod never sees one.
- `world_env(me, dimension)`: draws the sky, fog, clouds and light of `dimension`
  (`-1`, `0`, `1`) whatever the server's; `UMI_WORLD_ENV_NONE` gives it back.

The game menu shows a replaced button in its place, with the mod's label, and a click
no longer opens the vanilla screen. The inventory buttons are drawn only on the
player's own inventory, in a column on the right of its window, 20 pixels high, from
the cosmetics slot down, without gaps for the empty slots.

### Rules

- Later mod in load order wins a slot or the environment; a disabled mod's are kept
  but not drawn, like its looks.
- Forgotten when the connection ends, with the looks.
- `screen_button` needs no permission: it changes neither the world nor what the
  server sees, and a click only reaches the mod. `world_env` needs `appearance`
  (ADR-0110): it can make a dark place bright, so server-compatible mode holds it off.
- `DENIED` while the mod is not enabled; `INVALID_ARGUMENT` for a bad slot, key,
  label or dimension.

## Consequences

- The mod decides what a click does: the PLSP mod sends the command of the button's
  click event, as the player would type it.
- The light of the Nether (no sky light, brighter darkness) follows the environment
  as in AZ; block light and the light the server computes are unchanged.
- One more `UmiHost` size assertion; no struct changes.

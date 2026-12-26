# 0113. Default setup of a fresh install

Status: accepted (owner request, 2026-12-20).

## Context

A fresh install started with the Vanilla theme and only the FPS and Capes mods on.
The owner wants a new player to land on the Umicraft look with the usual PvP-client
mods already active.

## Decision

- **Theme.** `ThemeSetting` defaults to `Ember` (ADR-0078). An unknown theme name in
  `options.toml` now also reads as `Ember`, so it keeps matching the default. A saved
  `theme = "vanilla"` is still honoured. `ThemeId::default()` in `umicraft-ui` stays
  `Vanilla`: it is the library's fallback before the options are loaded.
- **Title screen.** Unchanged: `Modern` was already the default (ADR-0056).
- **Mods on by default.** `zoom`, `scoreboard`, `legacy_animations` and
  `toggle_sprint` join `fps` and `capes`. Their `default_enabled` flips to `true`;
  every other mod stays off. Amended: `item_inspector` is on too (ADR-0114).

## Consequences

- Only a fresh install sees the change. The client writes the theme and the
  `enabled` flag of every known mod on each save, so an existing `options.toml`
  keeps its look and its mods.
- With `scoreboard` on, the sidebar numbers are hidden by default (its
  `show_scores` setting defaults to off).
- With `legacy_animations` on, the 1.7 animations replace the 1.8 ones by default.

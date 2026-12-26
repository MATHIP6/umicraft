# ADR-0115: post effects are read from the user's jar and translated

- Status: accepted
- Date: 2026-12-25

## Context

"Super Secret Settings", the view of a spectated creeper, spider or enderman
and the spectator outlines are `ShaderGroup`s: JSON chains of full-screen
passes with GLSL 1.20 programs, all in the game jar. They are Mojang assets, so
they cannot be in the repository or in a release (spec §3). wgpu does not
compile GLSL 1.20.

## Decision

- `umicraft-render::post` reads an effect through the `PostFiles` trait. The
  client implements it with `GameFiles`: the active resource packs over the
  user's verified jar. Nothing is shipped; without the jar the button does
  nothing.
- The programs are translated when the effect is chosen: `pp-rs`, naga's own
  GLSL preprocessor, expands the macros, `post::glsl` rewrites the tokens that
  differ, and naga parses and validates the result. wgpu gets the naga module.
- A pack can hold any program. A file that is missing, does not parse, or that
  the device refuses is a typed `PostError`, logged, and the game is drawn as
  it is.
- The spectator outlines use the same chain: the silhouettes of the players are
  drawn on nothing, `entity_outline.json` turns them into outlines, and the
  result is laid over the game. The effect is loaded the first time the key is
  held.
- The targets have their bottom row first, as in OpenGL, because the programs
  count on it. The scene is flipped on the way in and on the way out.

## Alternatives

- Writing original WGSL effects: 24 effects that would only look alike, and no
  support for the effects of resource packs.
- Matching the vanilla programs by name with hand-written WGSL: the same work,
  and a port of Mojang's sources in the repository.

## Consequences

- `naga` (`glsl-in`), `pp-rs` (BSD-3-Clause), `serde` and `serde_json` become
  direct dependencies of `umicraft-render`. The first two were already built
  as dependencies of wgpu and naga.
- With no effect a frame costs nothing extra.
- Deviation: the vignette, the pumpkin and the portal go through the effect
  too. They are drawn in one pass with the overlays of the eye; the reference
  draws them after the effect.
- Deviation: F4 does not switch the effect off and on, as F4 can be bound to
  an action here (ADR-0108).

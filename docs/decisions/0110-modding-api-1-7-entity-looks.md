# ADR-0110 — Modding API 1.7: entity looks

Status: accepted (2026-12-15)

## Context

Servers that speak AZ Launcher's PLSP channel change how entities look on the
client: the size and the opacity of a model, the model itself (a player drawn as
a pig), the name tag (its text, the distance and opacity it is drawn at, a frame,
lines above and below it) and the items an entity is drawn with (cosmetics over
the real armour or held item). The `plsp-umicraft` mod decodes these packets
(ADR-0109 lets it announce PLSP) but has no way to apply them: API 1.4 lets a mod
mark an entity for a post pass, nothing more.

The owner chose (2026-12-15) to support the entity metadata, the cosmetic
equipment, the world environment and the interface buttons, and to change only
what is **drawn**: the hitbox, the eye height and everything the server or the
physics read stay vanilla. This ADR covers the entity part; the world environment
and the buttons are a later version.

## Decision

API **1.7**, append-only as in ADR-0087. The exact types are frozen in
`docs/tasks/api-1.7/README.md`.

### Retained looks

A look is set once and kept, not drawn every frame: the server sends a change when
it happens, from the network thread, while the entities are drawn on the render
thread. Four host functions, callable from **any thread**:

- `look_body(me, target, look)`: scale (width, height, depth), opacity, model and
  model offset, each present by a flag;
- `look_tag(me, target, slot, look)`: the main name tag (slot 0) or an extra line
  above (1) or below (2) it: text, frame colour and, for the normal, sneaking and
  pointed-at states, distance, opacity, through-wall opacity, scale and team rule;
- `look_item(me, target, slot, look)`: the item drawn in the held slot or one of
  the four armour slots, or an empty slot;
- `look_clear(me)`: forgets every look of the mod.

A null `look` removes that part for that target. The **target** is an entity id or
a player UUID: a server may describe a player before it spawns, so the host matches
a UUID to the entity at draw time.

### What is drawn

- **Scale**: the model is scaled about the entity's feet; the name tags rise with
  the height. Hitbox, shadow and collisions are unchanged.
- **Opacity**: below 1 the model is drawn in the translucent entity pass at that
  opacity; at 0 it is not drawn (its tags still are).
- **Model**: the entity is drawn as another living entity type (a 1.8 mob type id,
  or a player) in that type's default variant, with the entity's own pose, plus an
  offset in blocks. An unknown id keeps the entity's own model.
- **Tags**: the main slot replaces the vanilla tag's text (empty keeps the
  entity's name) and its parameters, a negative value keeping the vanilla one; the
  extra lines are drawn with the same rules. The team rule compares the viewer's
  scoreboard team with the entity's. The frame is a one-pixel border of the colour.
- **Items**: the given item (id, damage, raw NBT for colours and the glint) or
  nothing is drawn instead of the real one. The inventory is unchanged.

When several mods set the same part of the same target, the later one in load order
wins.

### Lifetime

Looks belong to the connection: the host forgets all of them when a session ends,
since entity ids are per server. A disabled mod's looks are kept but not drawn, so
switching it back on restores them.

### Permission

New permission `appearance`: without it the four functions answer `DENIED`. It
changes how other players look, which could help a player in a fight (a larger
or opaque enemy), so **server-compatible mode holds such a mod off**, like
`network_packets` and `movement`. The mods menu shows it.

### Limits

Per mod: 4096 targets; tag text at most 256 UTF-16 units; NBT at most 32 KiB.
Scale in `0.01..=16`, opacity in `0..=1`, offsets within 16 blocks, tag distance at
most 256 blocks and tag scale at most 16; anything else is `INVALID_ARGUMENT` and
changes nothing.

## Consequences

- A 1.7 mod is refused by a 1.6 host; 1.0 to 1.6 mods load unchanged.
- The client merges the looks again only when one changed or a mod was switched,
  then reads a map per entity it meshes: nothing per frame for a client without
  looks.
- PLSP features that need gameplay changes (hitbox scale, eye heights) or the
  inventory screen (hidden slots, tooltips, symbols) stay out of scope.

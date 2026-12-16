# Entity looks

How the client draws an entity, changed by a mod and kept until changed (API 1.7,
ADR-0110). Everything on this page needs `appearance = true` in the `[permissions]`
table of `mod.toml`: without it every call answers `DENIED`. Server-compatible mode
holds such a mod off.

Only what is **drawn** changes. The hitbox, the eye height, the collisions and
everything the server reads stay vanilla.

## Targets and lifetime

A look applies to an entity id (`Target::Entity`) or to a player's UUID
(`Target::Player`), which the client matches to the player's entity when it draws it,
even if the player spawns after the call. When an entity has both, what was set for
its id wins, part by part.

Looks are kept until the mod changes or removes them (`None`), calls `clear`, or the
connection ends: entity ids belong to one server. A disabled mod's looks are kept but
not drawn. When two mods set the same part of the same target, the later one in load
order wins. The functions can be called from any thread; a mod may hold looks for at
most 4096 targets (`BUSY` past that).

## Body: `look_body`

| Field | Range | Effect |
|---|---|---|
| `scale` | each factor `0.01..=16` | width, height and depth of the model, about the feet; the name tag rises with the height |
| `opacity` | `0..=1` | below 1 the model is drawn translucent; at 0 it is not drawn (its tags still are) |
| `model` | a 1.8 mob type id (`Spawn Mob`: 90 pig, 54 zombie, ...) or `-1` for the player model | the entity is drawn as that type, in its default variant, with its own pose; an id the client cannot draw (not a mob, or the dragon) keeps the entity's model |
| `model_offset` | each within 16 blocks | added to the position of the model |

## Tags: `look_tag`

Slot `0` is the entity's name tag, `1` a line above it, `2` a line below it. A tag
has a legacy `§` text (at most 256 UTF-16 units; empty on the main slot keeps the
entity's name, an empty extra line is not drawn), an optional one-pixel frame colour,
and three states: standing, sneaking, and pointed at by the local player (which only
refines the opacity, the scale and the team rule). In each state a negative distance
or opacity, or a zero scale, keeps the vanilla value:

| Field | Vanilla | Range |
|---|---|---|
| `distance` | 64 blocks (32 sneaking) | at most 256 |
| `opacity` | 1 | `0..=1` |
| `wall_opacity` | 0.125 (the copy seen through blocks) | `0..=1` |
| `scale` | 1 | at most 16 |
| `teams` | always | always, never (hidden from anyone in a team), hide from other teams, hide from the entity's team |

## Items: `look_item`

Slots `0` held, `1` feet, `2` legs, `3` chest, `4` head. An item (id, damage and the
raw NBT compound of its slot, at most 32 KiB, for leather colours, skull owners and the
glint) is drawn instead of the real one, or `-1` draws the slot empty. The inventory is
unchanged.

## Rust

```rust
let looks = cx.looks();
let target = Target::Player(uuid);
looks.body(target, Some(&BodyLook { scale: Some([1.0, 1.5, 1.0]), ..BodyLook::default() }))?;
looks.tag(target, TagSlot::Above, Some(&TagLook { text: "§6Champion", ..TagLook::default() }))?;
looks.item(target, ItemSlot::Head, Some(&ItemLook::Item { id: 86, damage: 0, nbt: &[] }))?;
looks.body(target, None)?; // back to its own size
```

# 0114. Item Inspector mod

Status: accepted (owner request, 2026-12-25).

## Context

Vanilla places a tooltip next to the pointer and lets the screen edges cut it, so
the top of a long lore cannot be read. Players also want to see the NBT of an item
without a command.

## Decision

- **A built-in visual mod, `item_inspector`**, on by default (ADR-0113), with two
  settings: `scroll_speed` (rows per notch, `1..=10`, default `3`) and `show_nbt`
  (toggle, default on).
- **Scrolling.** The wheel scrolls the tooltip vertically, Shift + wheel
  sideways, and only on an axis where the box is larger than the screen. The box
  moves as a whole and opens on its title. A box that would fit but that an edge
  cuts is brought back inside; any other box keeps the vanilla place and look.
- **The wheel goes to the tooltip first.** In the creative window it reaches the
  item list only when the tooltip does not scroll on that axis. At the end of the
  text the tooltip still takes the wheel, so the list does not jump.
- **NBT while Control is held.** `umicraft_game::inventory::tooltip::nbt_lines`
  lists `id`, `Damage`, `Count` and `tag`, indented, with entry counts. It is for
  reading, not for parsing back: numbers have no type suffix and `§` codes stay
  visible. Control + Q still drops the stack.
- **Bounds.** The tag is server data: 512 characters a string, 32 numbers an
  array, 256 entries a container, about 1000 lines in all, then `... +N`. A tag that
  does not parse is an error line.
- **What resets the scroll.** Another slot, another item id, or switching between
  the description and the NBT. A changed lore does not, because servers rewrite
  menu items continuously; the offset is only clamped to the new size.

## Consequences

- `umicraft_ui::widgets::tooltip` gains `TooltipScroll` and `scrolled_tooltip`;
  `tooltip` is unchanged for its other callers.
- The client keeps one `mods::item_inspector::ItemInspector`, given to the
  inventory and creative screens. The NBT rows are cached until the stack changes.
- Not covered: items hovered in the chat (the wheel scrolls the chat there),
  copying the NBT, and rebinding Control.
- The mod changes only what the local player sees; nothing is sent to the server.

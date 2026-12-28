# Screen buttons and the world environment

API 1.8 (ADR-0111). What a mod sets here is kept until it changes it or the connection
ends, can be set from any thread, and a later mod in load order wins a slot.

## Buttons

`screen_button(me, slot, key, label)` puts a button in one of ten slots:

| Slot | Constant | Where |
|---|---|---|
| 0 | `UMI_SCREEN_MENU_ACHIEVEMENTS` | the achievements button of the game menu, replaced |
| 1 | `UMI_SCREEN_MENU_STATS` | the statistics button of the game menu, replaced |
| 2 | `UMI_SCREEN_INVENTORY_COSMETICS` | the player's inventory, 60×20 inside the window: under the crafting grid, or in the Inventory tab of the creative window |
| 3–9 | `UMI_SCREEN_INVENTORY_BUTTON` + n | the player's inventory, 120×20, row n of a column on the right of the window, survival or creative (every tab) |

The label is legacy `§` text (at most 64 UTF-16 units), drawn without its codes in
the colour of its first coloured part; an empty label gives the slot back. The key
(1 to 64 bytes) is the mod's own. A replaced game menu button no longer opens the
vanilla screen. The inventory buttons are drawn with the resource packs' button texture
under every UI theme; an empty slot leaves its row empty, and a long label overflows its
button as in vanilla.

A click sends `BUTTON_PRESSED` to the mod that set the button, and to it only, with
`module` `@screen` (`UMI_SCREEN_BUTTON_MODULE`; no module key starts with `@`) and the
mod's `key`. No permission is needed: a button changes nothing in the world, and what
a click does is up to the mod.

## World environment

`world_env(me, dimension)` draws the sky, fog, clouds and light of `-1` (Nether), `0`
(overworld) or `1` (End) whatever the server's dimension; `UMI_WORLD_ENV_NONE` gives
the server's back. It needs `appearance`, so server-compatible mode holds it off.
Block light and everything the server computes are unchanged.

## Rust

```rust
let screen = cx.screen();
screen.button(ScreenSlot::InventoryCosmetics, "cosmetics", "§6Cosmetics")?;
screen.world_env(Some(Dimension::End))?;

cx.observe::<ButtonPressed>(0, |event| {
    if event.is_screen() && event.key() == "cosmetics" {
        // open the server's cosmetics menu
    }
})?;
```

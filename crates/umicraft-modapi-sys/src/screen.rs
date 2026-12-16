// SPDX-License-Identifier: MIT OR Apache-2.0

//! Screen buttons and the world environment (API 1.8, ADR-0111).

/// `screen_button` slot: the achievements button of the game menu.
pub const UMI_SCREEN_MENU_ACHIEVEMENTS: u32 = 0;
/// `screen_button` slot: the statistics button of the game menu.
pub const UMI_SCREEN_MENU_STATS: u32 = 1;
/// `screen_button` slot: the cosmetics button of the player's inventory.
pub const UMI_SCREEN_INVENTORY_COSMETICS: u32 = 2;
/// `screen_button` slot: the first of the seven free buttons of the player's
/// inventory (3 to 9).
pub const UMI_SCREEN_INVENTORY_BUTTON: u32 = 3;
/// Number of `screen_button` slots.
pub const UMI_SCREEN_SLOTS: u32 = 10;
/// The `module` of a `BUTTON_PRESSED` sent for a screen button.
pub const UMI_SCREEN_BUTTON_MODULE: &str = "@screen";
/// `world_env`: no override, the server's dimension is drawn.
pub const UMI_WORLD_ENV_NONE: i32 = i32::MIN;

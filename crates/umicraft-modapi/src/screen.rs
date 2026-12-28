// SPDX-License-Identifier: MIT OR Apache-2.0

//! Screen buttons and the world environment (API 1.8).

use umicraft_modapi_sys::{
    UMI_SCREEN_INVENTORY_BUTTON, UMI_SCREEN_INVENTORY_COSMETICS, UMI_SCREEN_MENU_ACHIEVEMENTS,
    UMI_SCREEN_MENU_STATS, UMI_WORLD_ENV_NONE,
};

use crate::host::{self, utf8};
use crate::ModError;

/// Where a [`Screen`] button goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenSlot {
    /// Replaces the achievements button of the game menu.
    MenuAchievements,
    /// Replaces the statistics button of the game menu.
    MenuStats,
    /// The cosmetics button of the player's inventory, inside its window.
    InventoryCosmetics,
    /// One of the seven free buttons of the player's inventory, `0..7`, a row
    /// each on the right of its window.
    Inventory(u8),
}

impl ScreenSlot {
    fn raw(self) -> u32 {
        match self {
            Self::MenuAchievements => UMI_SCREEN_MENU_ACHIEVEMENTS,
            Self::MenuStats => UMI_SCREEN_MENU_STATS,
            Self::InventoryCosmetics => UMI_SCREEN_INVENTORY_COSMETICS,
            // Past 6 the host refuses the slot.
            Self::Inventory(n) => UMI_SCREEN_INVENTORY_BUTTON + u32::from(n),
        }
    }
}

/// A dimension whose sky, fog and light [`Screen::world_env`] draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dimension {
    /// The Nether.
    Nether,
    /// The overworld.
    Overworld,
    /// The End.
    End,
}

/// Buttons in the game menu and the player's inventory, and the world
/// environment. Everything set lasts until changed or the end of the
/// connection.
///
/// Cheap to copy and usable from any thread. Get one with
/// [`InitCx::screen`](crate::InitCx::screen).
///
/// ```ignore
/// cx.screen().button(ScreenSlot::InventoryCosmetics, "cosmetics", "§6Cosmetics")?;
/// // In a `ButtonPressed` handler:
/// if event.is_screen() && event.key() == "cosmetics" { /* ... */ }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Screen;

impl Screen {
    /// Puts a button reading `label` (legacy `§` text, at most 64 UTF-16 units)
    /// in `slot`; a click sends [`ButtonPressed`](crate::ButtonPressed) to this
    /// mod with `key` (1 to 64 bytes) and [`is_screen`](crate::ButtonPressed::is_screen)
    /// true. An empty `label` gives the slot back. A later mod in load order
    /// wins a slot.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] with `DENIED` while the mod is disabled, with
    /// `INVALID_ARGUMENT` for a bad slot, key or label.
    pub fn button(&self, slot: ScreenSlot, key: &str, label: &str) -> Result<(), ModError> {
        host::call(|host, me| (host.screen_button)(me, slot.raw(), utf8(key), utf8(label)))
            .and_then(ModError::check)
    }

    /// Draws the sky, fog, clouds and light of `dimension` whatever the
    /// server's, or the server's again for `None`. Only what is drawn changes.
    ///
    /// Requires `appearance = true` in `mod.toml`.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] with `DENIED` without the permission or while
    /// the mod is disabled.
    pub fn world_env(&self, dimension: Option<Dimension>) -> Result<(), ModError> {
        let raw = match dimension {
            None => UMI_WORLD_ENV_NONE,
            Some(Dimension::Nether) => -1,
            Some(Dimension::Overworld) => 0,
            Some(Dimension::End) => 1,
        };
        host::call(|host, me| (host.world_env)(me, raw)).and_then(ModError::check)
    }
}

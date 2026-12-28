// SPDX-License-Identifier: MIT OR Apache-2.0

//! Screen buttons and the world environment (API 1.8, ADR-0111): what a mod set,
//! kept until changed, and merged with the looks into the client's
//! [`LookTable`](crate::LookTable).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use umicraft_modapi_sys::{UmiStatus, UMI_SCREEN_BUTTON_MODULE, UMI_WORLD_ENV_NONE};

use crate::context::ModContext;
use crate::events::ButtonPressed;
use crate::manifest::ModId;

/// Number of button slots: the two game menu buttons, the inventory cosmetics
/// button and seven inventory buttons.
pub const SCREEN_SLOTS: usize = 10;
/// Longest button key, in bytes.
pub const MAX_SCREEN_KEY_BYTES: usize = 64;
/// Longest button label, in UTF-16 units.
pub const MAX_SCREEN_LABEL_UNITS: usize = 64;

/// A slot of [`ScreenTable::buttons`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenSlot {
    /// The achievements button of the game menu.
    MenuAchievements,
    /// The statistics button of the game menu.
    MenuStats,
    /// The cosmetics button of the player's inventory.
    InventoryCosmetics,
    /// One of the seven free buttons of the player's inventory, `0..7`.
    Inventory(u8),
}

impl ScreenSlot {
    /// The slot's index in [`ScreenTable::buttons`].
    #[must_use]
    pub fn index(self) -> usize {
        match self {
            Self::MenuAchievements => 0,
            Self::MenuStats => 1,
            Self::InventoryCosmetics => 2,
            Self::Inventory(n) => 3 + usize::from(n),
        }
    }
}

/// A mod's button in a screen slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenButton {
    /// The mod a click goes to.
    pub owner: ModId,
    /// The mod's key for the button.
    pub key: Arc<str>,
    /// Legacy `§` text.
    pub label: Arc<str>,
}

/// The buttons and the world environment of every enabled mod, later mods
/// winning a slot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenTable {
    /// By slot index ([`ScreenSlot::index`]).
    pub buttons: [Option<ScreenButton>; SCREEN_SLOTS],
    /// The dimension whose sky, fog and light are drawn, `None` for the server's.
    pub world_env: Option<i8>,
}

impl ScreenTable {
    /// The button of `slot`, if a mod set one.
    #[must_use]
    pub fn button(&self, slot: ScreenSlot) -> Option<&ScreenButton> {
        self.buttons.get(slot.index()).and_then(Option::as_ref)
    }

    /// The buttons of the player's inventory with their slots, cosmetics first,
    /// without the empty slots.
    pub fn inventory_buttons(&self) -> impl Iterator<Item = (ScreenSlot, &ScreenButton)> {
        std::iter::once(ScreenSlot::InventoryCosmetics)
            .chain((0..7).map(ScreenSlot::Inventory))
            .filter_map(|slot| Some((slot, self.button(slot)?)))
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Default)]
struct ScreenState {
    buttons: [Option<(Arc<str>, Arc<str>)>; SCREEN_SLOTS],
    world_env: Option<i8>,
}

/// What one mod set.
#[derive(Debug, Default)]
pub(crate) struct ModScreen(Mutex<ScreenState>);

impl ModScreen {
    fn lock(&self) -> MutexGuard<'_, ScreenState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn clear(&self) {
        *self.lock() = ScreenState::default();
    }

    /// Lays what the mod `owner` set over `table`.
    pub(crate) fn overlay_into(&self, owner: &ModId, table: &mut ScreenTable) {
        let state = self.lock();
        for (slot, button) in table.buttons.iter_mut().zip(&state.buttons) {
            if let Some((key, label)) = button {
                *slot = Some(ScreenButton {
                    owner: owner.clone(),
                    key: Arc::clone(key),
                    label: Arc::clone(label),
                });
            }
        }
        if state.world_env.is_some() {
            table.world_env = state.world_env;
        }
    }
}

impl ModContext {
    /// Sets the button of `slot` to `label` and `key`, or gives the slot back for
    /// an empty label.
    ///
    /// `DENIED` while the mod is not enabled; `INVALID_ARGUMENT` for a slot past
    /// [`SCREEN_SLOTS`], an empty or too long key, or a too long label. Callable
    /// from any thread.
    pub fn set_screen_button(&self, slot: u32, key: &str, label: &str) -> UmiStatus {
        let slot = slot as usize;
        let valid_key = !key.is_empty() && key.len() <= MAX_SCREEN_KEY_BYTES;
        if slot >= SCREEN_SLOTS
            || (!label.is_empty() && !valid_key)
            || label.encode_utf16().count() > MAX_SCREEN_LABEL_UNITS
        {
            return UmiStatus::INVALID_ARGUMENT;
        }
        if !self.is_enabled() {
            return UmiStatus::DENIED;
        }
        self.screen.lock().buttons[slot] =
            (!label.is_empty()).then(|| (Arc::from(key), Arc::from(label)));
        self.shared.bump_looks();
        UmiStatus::OK
    }

    /// Draws the environment of `dimension` (`-1`, `0`, `1`), or the server's for
    /// `UMI_WORLD_ENV_NONE`.
    ///
    /// `DENIED` without the `appearance` permission or while the mod is not
    /// enabled; `INVALID_ARGUMENT` for another value.
    pub fn set_world_env(&self, dimension: i32) -> UmiStatus {
        let env = match dimension {
            UMI_WORLD_ENV_NONE => None,
            -1..=1 => Some(dimension as i8),
            _ => return UmiStatus::INVALID_ARGUMENT,
        };
        if !self.permissions().appearance || !self.is_enabled() {
            return UmiStatus::DENIED;
        }
        self.screen.lock().world_env = env;
        self.shared.bump_looks();
        UmiStatus::OK
    }
}

/// The [`ButtonPressed`] event for a click on `button`: module
/// `UMI_SCREEN_BUTTON_MODULE`, the mod's key, for the owner only.
#[must_use]
pub fn screen_button_pressed(button: &ScreenButton) -> ButtonPressed {
    ButtonPressed::new(button.owner.clone(), UMI_SCREEN_BUTTON_MODULE, &button.key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> ModId {
        name.parse().unwrap()
    }

    fn button(owner: &str, key: &str, label: &str) -> (ModId, ModScreen) {
        let screen = ModScreen::default();
        screen.lock().buttons[0] = Some((Arc::from(key), Arc::from(label)));
        (id(owner), screen)
    }

    #[test]
    fn later_mods_win_a_slot_and_the_environment() {
        let (a, first) = button("first", "a", "A");
        first.lock().world_env = Some(1);
        first.lock().buttons[4] = Some((Arc::from("x"), Arc::from("X")));
        let (b, second) = button("second", "b", "B");
        second.lock().world_env = Some(-1);
        let mut table = ScreenTable::default();
        first.overlay_into(&a, &mut table);
        second.overlay_into(&b, &mut table);
        let menu = table.button(ScreenSlot::MenuAchievements).unwrap();
        assert_eq!((menu.owner.as_str(), &*menu.label), ("second", "B"));
        assert_eq!(table.world_env, Some(-1));
        let inventory: Vec<(ScreenSlot, &str)> = table
            .inventory_buttons()
            .map(|(slot, button)| (slot, &*button.label))
            .collect();
        assert_eq!(inventory, [(ScreenSlot::Inventory(1), "X")]);
        assert_eq!(
            table.button(ScreenSlot::Inventory(1)).map(|b| &*b.key),
            Some("x")
        );
    }

    #[test]
    fn a_click_reaches_the_owner_with_the_screen_module() {
        let event = screen_button_pressed(&ScreenButton {
            owner: id("plsp"),
            key: Arc::from("cosmetics"),
            label: Arc::from("Cosmetics"),
        });
        assert_eq!(
            (event.module(), event.key()),
            (UMI_SCREEN_BUTTON_MODULE, "cosmetics")
        );
    }
}

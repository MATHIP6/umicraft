// SPDX-License-Identifier: MIT OR Apache-2.0

//! Data-driven inventory and container screens (vanilla 1.8 layouts).
//!
//! Every screen is a [`ScreenSpec`]: a GUI texture, its visible size and the
//! position of each slot, all in unscaled texture pixels. The numbers come
//! from the vanilla `Container*` classes (slot positions) and `Gui*` classes
//! (texture, size, progress sprites). [`ScreenKind::spec`] dispatches to one
//! file per screen and [`ScreenLayout`] places a spec in a viewport: auto GUI
//! scale ([`gui_scale`]), centring, slot rectangles and hit testing.
//!
//! Slot indices are *window* indices as the protocol numbers them: the player
//! window is 0 result, 1-4 grid, 5-8 armour, 9-35 backpack, 36-44 hotbar; a
//! container window has its own slots first, then 27 backpack and 9 hotbar
//! slots.
//!
//! ```
//! use umicraft_ui::screens::{ScreenKind, ScreenLayout};
//! use umicraft_ui::Rect;
//!
//! let layout = ScreenLayout::new(Rect::new(0.0, 0.0, 1280.0, 720.0), ScreenKind::Furnace);
//! assert_eq!(layout.slots.len(), 39);
//! ```

mod anvil;
mod beacon;
mod brewing;
mod chest;
mod crafting;
mod decoration;
mod dispenser;
pub mod effect_list;
mod enchanting;
mod furnace;
mod hopper;
mod horse;
mod interaction;
mod layout;
mod player;
mod scale;
mod screen_layout;
mod villager;

pub use anvil::{cost_line as anvil_cost_line, CostLine, CostText, COST_RIGHT, COST_Y};
pub use beacon::{effect_of as beacon_effect, tooltip as beacon_tooltip, BeaconTooltip};
pub use decoration::{Decoration, Fill, Sheet, SpriteRect};
pub use enchanting::row_available as enchant_row_available;
pub use interaction::{Dynamic, Hotspot, HotspotSpec, Label, ScreenState};
pub use scale::{
    gui_scale, gui_scale_option, set_gui_scale_option, set_unicode_font, ScaledResolution,
};
pub use screen_layout::ScreenLayout;
pub use villager::{DISABLED_CROSSES as TRADE_DISABLED_CROSSES, OFFER_ITEMS as TRADE_OFFER_ITEMS};

/// Which screen to show. More kinds are added as their windows are supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScreenKind {
    /// The player inventory (window 0).
    Player,
    /// A chest-like container with `rows` rows of nine slots (1..=6).
    Chest {
        /// Number of slot rows.
        rows: u8,
    },
    /// The crafting table.
    CraftingTable,
    /// The furnace.
    Furnace,
    /// The 3x3 dispenser, also used for droppers.
    Dispenser,
    /// The five-slot hopper.
    Hopper,
    /// The brewing stand.
    BrewingStand,
    /// The enchanting table (static layout).
    EnchantingTable,
    /// The anvil (static layout).
    Anvil,
    /// The beacon (static layout).
    Beacon,
    /// The villager trading screen (static layout).
    Villager,
    /// A horse inventory with `own_slots` slots of its own (2, or 17 with a
    /// chest).
    Horse {
        /// Number of window slots before the player part.
        own_slots: u8,
        /// Whether the horse can wear armour; without it the armour slot is
        /// neither drawn nor hoverable.
        armor: bool,
    },
}

/// One slot of a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotSpec {
    /// The window slot index.
    pub index: usize,
    /// Left edge of the 16x16 item area, in unscaled texture pixels.
    pub x: u32,
    /// Top edge of the 16x16 item area, in unscaled texture pixels.
    pub y: u32,
}

/// The static description of a screen.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenSpec {
    /// Name of the GUI atlas region, e.g. `"container/furnace"`.
    pub texture: &'static str,
    /// Visible width and height in unscaled pixels.
    pub size: (u32, u32),
    /// The pieces of the texture that make up the background. Most screens
    /// have one; chests have two (see `chest.rs`).
    pub background: Vec<Decoration>,
    /// The slots, in window order.
    pub slots: Vec<SlotSpec>,
}

impl ScreenSpec {
    /// A spec whose background is the texture's top-left `size` rectangle.
    fn single(texture: &'static str, size: (u32, u32), slots: Vec<SlotSpec>) -> Self {
        Self {
            texture,
            size,
            background: vec![Decoration::full((0, 0), size, (0, 0))],
            slots,
        }
    }
}

impl ScreenKind {
    /// The static layout of this screen.
    #[must_use]
    pub fn spec(self) -> ScreenSpec {
        match self {
            Self::Player => player::spec(),
            Self::Chest { rows } => chest::spec(rows),
            Self::CraftingTable => crafting::spec(),
            Self::Furnace => furnace::spec(),
            Self::Dispenser => dispenser::spec(),
            Self::Hopper => hopper::spec(),
            Self::BrewingStand => brewing::spec(),
            Self::EnchantingTable => enchanting::spec(),
            Self::Anvil => anvil::spec(),
            Self::Beacon => beacon::spec(),
            Self::Villager => villager::spec(),
            Self::Horse { own_slots, armor } => horse::spec(usize::from(own_slots), armor),
        }
    }

    /// The clickable parts of this screen, in unscaled texture pixels.
    #[must_use]
    pub fn hotspots(self) -> Vec<HotspotSpec> {
        match self {
            Self::EnchantingTable => enchanting::hotspots(),
            Self::Beacon => beacon::hotspots(),
            Self::Villager => villager::hotspots(),
            _ => Vec::new(),
        }
    }

    /// The dynamic sprites (flames, progress arrows, buttons) and labels for
    /// the state of the window. Screens without any return nothing.
    #[must_use]
    pub fn dynamic(self, state: &ScreenState<'_>) -> Dynamic {
        match self {
            Self::Furnace => Dynamic::sprites(furnace::decorations(state.properties)),
            Self::BrewingStand => Dynamic::sprites(brewing::decorations(state.properties)),
            Self::Anvil => anvil::dynamic(state),
            Self::EnchantingTable => enchanting::dynamic(state),
            Self::Beacon => beacon::dynamic(state),
            Self::Villager => villager::dynamic(state),
            _ => Dynamic::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [ScreenKind; 14] = [
        ScreenKind::Player,
        ScreenKind::Chest { rows: 3 },
        ScreenKind::Chest { rows: 6 },
        ScreenKind::CraftingTable,
        ScreenKind::Furnace,
        ScreenKind::Dispenser,
        ScreenKind::Hopper,
        ScreenKind::Chest { rows: 1 },
        ScreenKind::BrewingStand,
        ScreenKind::EnchantingTable,
        ScreenKind::Anvil,
        ScreenKind::Beacon,
        ScreenKind::Villager,
        ScreenKind::Horse {
            own_slots: 17,
            armor: true,
        },
    ];

    #[test]
    fn every_screen_has_unique_contiguous_slot_indices_inside_its_texture() {
        for kind in KINDS {
            let spec = kind.spec();
            for (i, slot) in spec.slots.iter().enumerate() {
                assert_eq!(slot.index, i, "{kind:?}");
                assert!(slot.x + 16 <= spec.size.0, "{kind:?} slot {i}");
                assert!(slot.y + 16 <= spec.size.1, "{kind:?} slot {i}");
            }
        }
    }

    #[test]
    fn container_screens_end_with_27_backpack_and_9_hotbar_slots() {
        // The beacon window is wider and its backpack starts at x = 36.
        for kind in KINDS
            .into_iter()
            .filter(|k| !matches!(k, ScreenKind::Player | ScreenKind::Beacon))
        {
            let spec = kind.spec();
            let own = spec.slots.len() - 36;
            assert_eq!(spec.slots[own].x, 8, "{kind:?}");
            assert_eq!(spec.slots[own + 27].y, spec.slots[own].y + 58, "{kind:?}");
        }
    }

    #[test]
    fn plain_screens_have_nothing_dynamic() {
        let state = ScreenState {
            properties: &[1, 2, 3, 4],
            ..ScreenState::default()
        };
        assert_eq!(ScreenKind::Hopper.dynamic(&state), Dynamic::default());
        assert!(ScreenKind::Hopper.hotspots().is_empty());
        assert!(!ScreenKind::Furnace
            .dynamic(&ScreenState::default())
            .decorations
            .is_empty());
        assert!(!ScreenKind::BrewingStand
            .dynamic(&state)
            .decorations
            .is_empty());
        assert_eq!(ScreenKind::EnchantingTable.hotspots().len(), 3);
        assert_eq!(ScreenKind::Villager.hotspots().len(), 2);
    }
}

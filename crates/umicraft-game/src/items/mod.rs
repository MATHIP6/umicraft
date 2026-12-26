// SPDX-License-Identifier: MIT OR Apache-2.0

//! The 1.8 item registry (P3).
//!
//! One [`ItemDef`] per numeric item id: registry name, stack and durability
//! limits and an [`ItemKind`] with the tool tier, armour material or food
//! values. The table is generated from MCP `Item.registerItems` by
//! `docs/tools/gen_item_data.py` (see `docs/sources.md`), so the client no
//! longer needs the hand-kept id lists of the M9 and P2 code.
//!
//! ```
//! use umicraft_game::items::{lookup, ItemKind};
//!
//! let sword = lookup(276).expect("diamond sword");
//! assert_eq!(sword.name, "diamond_sword");
//! assert_eq!(sword.max_damage, 1561);
//! assert!(matches!(sword.kind, ItemKind::Tool(..)));
//! ```

mod block_names;
mod egg_table;
mod fish;
pub mod kind;
mod name_table;
mod names;
mod potion_color;
mod potion_variants;
mod subtype_table;
mod table;
pub mod tint;

pub use kind::{ArmorMaterial, ArmorSlot, FoodValues, ItemKind, Tier, ToolKind};
pub(crate) use names::dye_colour;
pub use names::{spawn_egg_entity, unlocalized_name};
pub use potion_color::liquid_color as potion_liquid_color;
pub(crate) use potion_variants::{effects as potion_effects, Effect as PotionEffect};
pub use potion_variants::{is_instant_potion, potion_creative_damages};

/// The static description of one item id.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemDef {
    /// The numeric item id (the block id for a block item).
    pub id: u16,
    /// The registry name without the `minecraft:` prefix.
    pub name: &'static str,
    /// The maximum stack size (`Item.getItemStackLimit`).
    pub max_stack: u8,
    /// The durability (`Item.getMaxDamage`), 0 for an item without one.
    pub max_damage: u16,
    /// The behavioural class.
    pub kind: ItemKind,
}

impl ItemDef {
    /// Whether the item has a durability bar (`Item.isDamageable`).
    pub fn is_damageable(&self) -> bool {
        self.max_damage > 0
    }
}

/// Looks up an item by its numeric id, `None` for an unknown or negative id.
///
/// The table is sorted by id, so this is a binary search without allocation.
pub fn lookup(id: i32) -> Option<&'static ItemDef> {
    let id = u16::try_from(id).ok()?;
    let index = table::ITEMS.binary_search_by_key(&id, |def| def.id).ok()?;
    table::ITEMS.get(index)
}

/// Whether the item has subtypes (`Item.getHasSubtypes`): wool, dyes, potions,
/// maps... The advanced tooltip shows their damage after the id.
#[must_use]
pub fn has_subtypes(item_id: i16) -> bool {
    u16::try_from(item_id).is_ok_and(|id| subtype_table::SUBTYPES.binary_search(&id).is_ok())
}

/// Whether a mob, by its `EntityList` id, has a spawn egg
/// (`EntityList.entityEggs`).
#[must_use]
pub fn has_spawn_egg(mob_type: i16) -> bool {
    u8::try_from(mob_type).is_ok_and(|id| {
        egg_table::EGGS
            .binary_search_by_key(&id, |&(id, ..)| id)
            .is_ok()
    })
}

/// The block `Block.getBlockFromName` finds: by registry name (with or
/// without `minecraft:`), else by number, an unknown number giving air as the
/// defaulted registry does. `None` for an unknown name.
fn block_from_name(name: &str) -> Option<&'static (u16, &'static str, &'static str)> {
    let bare = name.strip_prefix("minecraft:").unwrap_or(name);
    let by_name = block_names::BLOCKS
        .iter()
        .find(|(_, known, _)| *known == bare);
    by_name.or_else(|| {
        let id = name.parse::<u16>().ok()?;
        let by_id = block_names::BLOCKS
            .iter()
            .find(|(known, _, _)| *known == id);
        by_id.or(block_names::BLOCKS.first())
    })
}

/// The unlocalised name of a block (`Block.getUnlocalizedName`, such as
/// `tile.water`) found the way `Block.getBlockFromName` finds it: by registry
/// name (with or without `minecraft:`), else by number. `None` for an unknown
/// name.
#[must_use]
pub fn block_unlocalized_name(name: &str) -> Option<&'static str> {
    block_from_name(name).map(|(_, _, unlocalized)| *unlocalized)
}

/// The id of the block `Block.getBlockFromName` finds, as the `CanPlaceOn` list
/// of an item names it. `None` for an unknown name.
#[must_use]
pub fn block_id_from_name(name: &str) -> Option<u16> {
    block_from_name(name).map(|(id, _, _)| *id)
}

/// The food values of an item stack, `None` when the item is not food.
///
/// Unlike `lookup(id).kind`, this honours the damage value: raw and cooked fish
/// derive their values from it (MCP `ItemFishFood.getHealAmount`).
pub fn food_value(id: i32, meta: i16) -> Option<FoodValues> {
    let def = lookup(id)?;
    if let Some(fish) = fish::fish_food(def.id, meta) {
        return Some(fish);
    }
    match def.kind {
        ItemKind::Food(values) => Some(values),
        _ => None,
    }
}

/// Every registered item, sorted by id.
pub fn all() -> &'static [ItemDef] {
    table::ITEMS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_sorted() {
        assert!(all().windows(2).all(|pair| pair[0].id < pair[1].id));
    }

    #[test]
    fn unknown_and_negative_ids_have_no_definition() {
        assert!(lookup(-1).is_none());
        assert!(lookup(30_000).is_none());
    }

    #[test]
    fn tools_and_armour_are_damageable_and_unstackable() {
        for def in all() {
            if matches!(def.kind, ItemKind::Tool(..) | ItemKind::Armor(..)) {
                assert!(def.is_damageable(), "{}", def.name);
                assert_eq!(def.max_stack, 1, "{}", def.name);
            }
        }
    }

    #[test]
    fn known_items_match_the_reference() {
        let stone = lookup(1).expect("stone");
        assert_eq!(
            (stone.name, stone.max_stack, stone.kind),
            ("stone", 64, ItemKind::Block)
        );
        let apple = lookup(322).expect("golden apple");
        assert_eq!(
            apple.kind,
            ItemKind::Food(FoodValues {
                hunger: 4,
                saturation: 1.2,
                always_edible: true
            })
        );
        assert_eq!(lookup(261).expect("bow").max_damage, 384);
    }

    fn food(id: i32, meta: i16) -> (u8, f32) {
        let values = food_value(id, meta).expect("food");
        (values.hunger, values.saturation)
    }

    #[test]
    fn fish_food_depends_on_the_damage_value() {
        assert_eq!(food(349, 0), (2, 0.1));
        assert_eq!(food(349, 1), (2, 0.1));
        assert_eq!(food(349, 2), (1, 0.1));
        assert_eq!(food(349, 3), (1, 0.1));
        assert_eq!(food(350, 0), (5, 0.6));
        assert_eq!(food(350, 1), (6, 0.8));
    }

    #[test]
    fn an_unknown_fish_damage_is_a_cod() {
        assert_eq!(food(349, 9), food(349, 0));
        assert_eq!(food(350, -1), food(350, 0));
    }

    #[test]
    fn other_food_uses_the_table_and_non_food_has_none() {
        assert_eq!(food(322, 0), (4, 1.2));
        assert!(food_value(276, 0).is_none());
        assert!(food_value(-5, 0).is_none());
    }
}

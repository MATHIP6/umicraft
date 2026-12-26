// SPDX-License-Identifier: MIT OR Apache-2.0

//! Pick block (the middle mouse button): which item a block or an entity
//! gives and how the hotbar changes.
//!
//! MCP `Minecraft.middleClickMouse` asks the block for its item
//! (`Block.getItem`, `Block.getDamageValue`) and `InventoryPlayer.setCurrentItem`
//! selects the hotbar slot that holds it; a creative player who has none gets
//! the item in the first free hotbar slot. Which blocks have an item at all comes
//! from the item registry ([`crate::items`]). With `Ctrl` a creative player
//! copies the block entity too ([`stack_with_block_entity`]).

mod block_entity;

pub use block_entity::{block_entity_nbt, stack_with_block_entity};

use umicraft_protocol::packets::play::ItemStack;
use umicraft_world::{BlockPos, BlockState};

use crate::entity::{EntityKind, EntityRecord};
use crate::items;
use crate::nbt::Nbt;
use crate::shapes::BlockSource;

/// The slots of the main inventory in vanilla order: the hotbar first
/// (MCP `InventoryPlayer.mainInventory`).
pub const MAIN_SLOTS: usize = 36;

/// The number of hotbar slots.
const HOTBAR: usize = 9;

/// Blocks that give another item than the item of their own id
/// (MCP `Block.getItem` overrides): `(block, item)`.
const REDIRECTS: &[(u16, i16)] = &[
    (26, 355),  // bed (BlockBed)
    (55, 331),  // redstone wire (BlockRedstoneWire)
    (59, 295),  // wheat (BlockCrops.getSeed)
    (60, 3),    // farmland (BlockFarmland)
    (62, 61),   // lit furnace (BlockFurnace)
    (63, 323),  // standing sign (BlockSign)
    (64, 324),  // oak door (BlockDoor)
    (68, 323),  // wall sign (BlockSign)
    (71, 330),  // iron door (BlockDoor)
    (75, 76),   // unlit redstone torch (BlockRedstoneTorch)
    (83, 338),  // sugar cane (BlockReed)
    (92, 354),  // cake (BlockCake)
    (99, 39),   // brown mushroom block (BlockHugeMushroom)
    (100, 40),  // red mushroom block
    (104, 361), // pumpkin stem (BlockStem)
    (105, 362), // melon stem
    (93, 356),  // unpowered repeater (BlockRedstoneRepeater)
    (94, 356),  // powered repeater
    (115, 372), // nether wart (BlockNetherWart)
    (117, 379), // brewing stand (BlockBrewingStand)
    (118, 380), // cauldron (BlockCauldron)
    (124, 123), // lit redstone lamp (BlockRedstoneLight)
    (127, 351), // cocoa (BlockCocoa, dye)
    (132, 287), // tripwire (BlockTripWire)
    (140, 390), // flower pot (BlockFlowerPot)
    (141, 391), // carrots (BlockCrops)
    (142, 392), // potatoes (BlockCrops)
    (144, 397), // skull (BlockSkull)
    (149, 404), // unpowered comparator (BlockRedstoneComparator)
    (150, 404), // powered comparator
    (176, 425), // standing banner (BlockBanner)
    (177, 425), // wall banner
    (178, 151), // inverted daylight detector (BlockDaylightDetector)
    (193, 427), // spruce door
    (194, 428), // birch door
    (195, 429), // jungle door
    (196, 430), // acacia door
    (197, 431), // dark oak door
];

/// Blocks whose item exists but that return no item when picked
/// (`BlockMobSpawner.getItem` and `BlockDragonEgg.getItem` return `null`).
const NO_PICK: &[u16] = &[52, 122];

/// The upper half and the flower of a double plant.
const DOUBLE_PLANT: u16 = 175;
const DOUBLE_PLANT_UPPER: u8 = 8;

/// Blocks whose damage value is a variant of the item, with the mask
/// `damageDropped` applies to the metadata (MCP `Block.damageDropped`).
const VARIANTS: &[(u16, u8)] = &[
    (1, 0xF),   // stone
    (3, 0xF),   // dirt
    (5, 0xF),   // planks
    (6, 0x7),   // sapling
    (12, 0xF),  // sand
    (17, 0x3),  // log
    (18, 0x3),  // leaves
    (19, 0x1),  // sponge
    (24, 0xF),  // sandstone
    (31, 0xF),  // tall grass
    (35, 0xF),  // wool
    (38, 0xF),  // flower
    (44, 0x7),  // stone slab
    (95, 0xF),  // stained glass
    (97, 0xF),  // monster egg
    (98, 0xF),  // stone brick
    (126, 0x7), // wooden slab
    (139, 0xF), // cobblestone wall
    (159, 0xF), // stained clay
    (160, 0xF), // stained glass pane
    (161, 0x3), // leaves 2
    (162, 0x3), // log 2
    (171, 0xF), // carpet
    (175, 0x7), // double plant
    (179, 0xF), // red sandstone
    (168, 0xF), // prismarine
    (182, 0x7), // red sandstone slab
];

/// The double-slab blocks and the single slab they give.
const DOUBLE_SLABS: &[(u16, i16)] = &[(43, 44), (125, 126), (181, 182)];

/// The item a block gives when picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickedItem {
    /// The item id.
    pub id: i16,
    /// The damage value (the variant of the block).
    pub damage: i16,
    /// Whether the item has variants, so that the damage value takes part in
    /// the search (MCP `Item.getHasSubtypes`).
    pub has_subtypes: bool,
}

/// The item that picking the block at `pos` gives, `None` for a block without
/// item. `contents` is the block entity as the server sent it, which tells the
/// kind of a skull and the plant of a flower pot.
///
/// MCP `Minecraft.middleClickMouse` lines 2478-2500.
#[must_use]
pub fn picked_item<W: BlockSource + ?Sized>(
    world: &W,
    pos: BlockPos,
    contents: Option<&Nbt>,
) -> Option<PickedItem> {
    let state = world.block(pos.x, pos.y, pos.z);
    // `BlockDoublePlant.getVariant`: the lower half knows the flower.
    let upper = state.id() == DOUBLE_PLANT && state.metadata() & DOUBLE_PLANT_UPPER != 0;
    let state = if upper {
        world.block(pos.x, pos.y - 1, pos.z)
    } else {
        state
    };
    item_of(state, contents)
}

/// `Block.getItem` and `Block.getDamageValue`.
fn item_of(block: BlockState, contents: Option<&Nbt>) -> Option<PickedItem> {
    let id = block.id();
    if NO_PICK.contains(&id) {
        return None;
    }
    let content = |key: &str| contents?.get(key)?.as_int().map(|value| value as i16);
    let (item_id, damage) = match id {
        // The planted item, if any (`BlockFlowerPot.getItem`).
        140 => match content("Item") {
            Some(plant) if plant > 0 => (plant, content("Data").unwrap_or(0)),
            _ => (390, 0),
        },
        // `BlockSkull.getDamageValue`.
        144 => (397, content("SkullType").unwrap_or(0)),
        _ => (item_id_of(block)?, damage_of(block)),
    };
    // A block without a registered item (air, liquids, fire, portals, the
    // moving piston) gives nothing (MCP `Block.getItem` is null).
    items::lookup(i32::from(item_id))?;
    Some(PickedItem {
        id: item_id,
        damage,
        has_subtypes: items::has_subtypes(item_id),
    })
}

fn item_id_of(block: BlockState) -> Option<i16> {
    let id = block.id();
    // `BlockPistonExtension.getItem`: the head knows whether it is sticky.
    if id == 34 {
        return Some(if block.metadata() & 8 != 0 { 29 } else { 33 });
    }
    DOUBLE_SLABS
        .iter()
        .chain(REDIRECTS)
        .find(|(from, _)| *from == id)
        .map_or_else(|| i16::try_from(id).ok(), |&(_, item)| Some(item))
}

/// `Block.damageDropped`, or the `getDamageValue` that replaces it.
fn damage_of(block: BlockState) -> i16 {
    let meta = block.metadata();
    let damage = match block.id() {
        // Double slabs.
        43 | 125 | 181 => meta & 7,
        // Cocoa: brown dye.
        127 => 3,
        // Anvil: the wear is above the facing.
        145 => meta >> 2,
        // Quartz: the three pillar directions are one item.
        155 => meta.min(2),
        id => VARIANTS
            .iter()
            .find(|(variant, _)| *variant == id)
            .map_or(0, |&(_, mask)| meta & mask),
    };
    i16::from(damage)
}

/// The item that picking an entity gives a creative player, `None` for an
/// entity without one (MCP `Minecraft.middleClickMouse` lines 2517-2589).
#[must_use]
pub fn picked_entity(entity: &EntityRecord) -> Option<PickedItem> {
    let plain = |id: i16| PickedItem {
        id,
        damage: 0,
        has_subtypes: false,
    };
    Some(match entity.kind {
        EntityKind::Painting => plain(321),
        EntityKind::LeashKnot => plain(420),
        EntityKind::ItemFrame => match &entity.item {
            Some(framed) => PickedItem {
                id: framed.item_id,
                damage: framed.damage,
                has_subtypes: true,
            },
            None => plain(389),
        },
        // `EntityMinecart.EnumMinecartType`, the data of the spawn packet.
        EntityKind::Minecart => plain(match entity.object_data {
            1 => 342,
            2 => 343,
            3 => 407,
            5 => 408,
            6 => 422,
            _ => 328,
        }),
        EntityKind::Boat => plain(333),
        EntityKind::ArmorStand => plain(416),
        kind => {
            let mob = i16::from(kind.mob_type()?);
            items::has_spawn_egg(mob).then_some(PickedItem {
                id: 383,
                damage: mob,
                has_subtypes: true,
            })?
        }
    })
}

/// What picking changes in the inventory.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Pick {
    /// The hotbar slot to select, if it changes.
    pub select: Option<u8>,
    /// The slots whose content changes, as `(vanilla index, stack)`.
    pub changed: Vec<(usize, ItemStack)>,
}

/// Applies `InventoryPlayer.setCurrentItem(item, damage, hasSubtypes, creative)`
/// to the main inventory (vanilla order: the hotbar first).
///
/// `selected` is the selected hotbar slot. Without creative mode the pick only
/// selects a hotbar slot that already holds the item. In creative mode it
/// takes the first free hotbar slot, and fills it with the item (or with the
/// stack found in the main inventory, which is swapped out).
#[must_use]
pub fn pick_block(
    slots: &[Option<ItemStack>; MAIN_SLOTS],
    selected: u8,
    picked: PickedItem,
    creative: bool,
) -> Pick {
    let matches = |stack: &Option<ItemStack>, with_damage: bool| {
        stack.as_ref().is_some_and(|stack| {
            stack.item_id == picked.id && (!with_damage || stack.damage == picked.damage)
        })
    };
    let found = slots
        .iter()
        .position(|stack| matches(stack, picked.has_subtypes));
    if let Some(found) = found.filter(|&found| found < HOTBAR) {
        return Pick {
            select: Some(found as u8),
            changed: Vec::new(),
        };
    }
    if !creative {
        return Pick::default();
    }
    let free = slots.iter().position(Option::is_none);
    let target = free
        .filter(|&free| free < HOTBAR)
        .unwrap_or(usize::from(selected));
    let mut pick = Pick {
        select: (target != usize::from(selected)).then_some(target as u8),
        changed: Vec::new(),
    };
    let existing = slots.iter().position(|stack| matches(stack, true));
    let size = existing
        .and_then(|index| slots[index].as_ref())
        .map_or(1, |stack| stack.stack_size);
    if let Some(index) = existing {
        let displaced = slots[target].clone().unwrap_or(ItemStack::EMPTY);
        pick.changed.push((index, displaced));
    }
    pick.changed.push((
        target,
        ItemStack {
            item_id: picked.id,
            stack_size: size,
            damage: picked.damage,
            nbt: None,
        },
    ));
    pick
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::EntityId;

    fn picked_item(state: BlockState) -> Option<PickedItem> {
        item_of(state, None)
    }

    fn stack(id: i16, size: i8, damage: i16) -> Option<ItemStack> {
        Some(ItemStack {
            item_id: id,
            stack_size: size,
            damage,
            nbt: None,
        })
    }

    fn empty_slots() -> [Option<ItemStack>; MAIN_SLOTS] {
        std::array::from_fn(|_| None)
    }

    #[test]
    fn a_block_gives_the_item_of_its_id() {
        let stone = picked_item(BlockState::new(4, 0)).unwrap();
        assert_eq!((stone.id, stone.damage, stone.has_subtypes), (4, 0, false));
    }

    #[test]
    fn variants_keep_their_metadata() {
        let wool = picked_item(BlockState::new(35, 14)).unwrap();
        assert_eq!((wool.id, wool.damage, wool.has_subtypes), (35, 14, true));
        // A log keeps the wood type, not the orientation bits.
        let log = picked_item(BlockState::new(17, 0b1001)).unwrap();
        assert_eq!(log.damage, 1);
    }

    #[test]
    fn blocks_may_give_another_item() {
        assert_eq!(picked_item(BlockState::new(55, 3)).unwrap().id, 331);
        assert_eq!(picked_item(BlockState::new(64, 0)).unwrap().id, 324);
        assert_eq!(picked_item(BlockState::new(43, 2)).unwrap().id, 44);
        assert_eq!(picked_item(BlockState::new(43, 2)).unwrap().damage, 2);
    }

    /// Regression test: cocoa gave black ink, the stems and the mushroom blocks
    /// a block no player can hold, quartz pillars and worn anvils the plain item.
    #[test]
    fn special_blocks_give_their_item_and_damage() {
        // (block, metadata, item, damage)
        for (id, meta, item, damage) in [
            (127, 9, 351, 3),
            (104, 7, 361, 0),
            (99, 14, 39, 0),
            (132, 4, 287, 0),
            (34, 9, 29, 0),
            (34, 1, 33, 0),
            (145, 6, 145, 1),
            (155, 4, 155, 2),
            (178, 3, 151, 0),
            (176, 8, 425, 0),
        ] {
            let picked = picked_item(BlockState::new(id, meta)).unwrap();
            assert_eq!((picked.id, picked.damage), (item, damage), "{id}:{meta}");
        }
    }

    #[test]
    fn a_skull_and_a_flower_pot_give_what_their_block_entity_says() {
        let contents = Nbt::Compound(vec![
            ("SkullType".into(), Nbt::Byte(3)),
            ("Item".into(), Nbt::Int(38)),
            ("Data".into(), Nbt::Int(5)),
        ]);
        let skull = item_of(BlockState::new(144, 1), Some(&contents)).unwrap();
        assert_eq!((skull.id, skull.damage), (397, 3));
        let pot = item_of(BlockState::new(140, 0), Some(&contents)).unwrap();
        assert_eq!((pot.id, pot.damage), (38, 5));
        let empty = item_of(BlockState::new(140, 0), None).unwrap();
        assert_eq!((empty.id, empty.damage), (390, 0));
    }

    #[test]
    fn the_upper_half_of_a_double_plant_asks_the_lower_one() {
        struct Rose;
        impl BlockSource for Rose {
            fn block(&self, _: i32, y: i32, _: i32) -> BlockState {
                BlockState::new(175, if y == 0 { 4 } else { 10 })
            }
        }
        let picked = super::picked_item(&Rose, BlockPos::new(0, 1, 0), None).unwrap();
        assert_eq!((picked.id, picked.damage), (175, 4));
    }

    #[test]
    fn entities_give_their_item_or_their_spawn_egg() {
        let entity = |kind| EntityRecord::new(EntityId(1), kind, glam::DVec3::ZERO, 0.0, 0.0);
        let item = |record: &EntityRecord| picked_entity(record).map(|item| (item.id, item.damage));
        assert_eq!(item(&entity(EntityKind::Boat)), Some((333, 0)));
        assert_eq!(item(&entity(EntityKind::ItemFrame)), Some((389, 0)));
        assert_eq!(item(&entity(EntityKind::Creeper)), Some((383, 50)));
        assert_eq!(item(&entity(EntityKind::ZombieVillager)), Some((383, 54)));
        // No egg for a golem, a player or a dropped item.
        for kind in [EntityKind::IronGolem, EntityKind::Player, EntityKind::Item] {
            assert_eq!(item(&entity(kind)), None, "{kind:?}");
        }
        let mut cart = entity(EntityKind::Minecart);
        cart.object_data = 5;
        assert_eq!(item(&cart), Some((408, 0)));
        let mut frame = entity(EntityKind::ItemFrame);
        frame.item = Some(crate::entity::EntityItem {
            item_id: 351,
            damage: 4,
            count: 1,
            nbt: None,
        });
        assert_eq!(item(&frame), Some((351, 4)));
    }

    #[test]
    fn air_and_liquids_give_nothing() {
        for id in [0, 8, 9, 10, 11, 36, 51, 52, 90, 119] {
            assert_eq!(picked_item(BlockState::new(id, 0)), None, "{id}");
        }
    }

    fn picked(id: i16, damage: i16, has_subtypes: bool) -> PickedItem {
        PickedItem {
            id,
            damage,
            has_subtypes,
        }
    }

    #[test]
    fn the_hotbar_slot_that_holds_the_item_is_selected() {
        let mut slots = empty_slots();
        slots[5] = stack(4, 10, 0);
        let pick = pick_block(&slots, 0, picked(4, 0, false), false);
        assert_eq!(pick.select, Some(5));
        assert!(pick.changed.is_empty());
    }

    #[test]
    fn the_variant_must_match_when_the_item_has_subtypes() {
        let mut slots = empty_slots();
        slots[2] = stack(35, 1, 3);
        slots[6] = stack(35, 1, 14);
        let pick = pick_block(&slots, 0, picked(35, 14, true), false);
        assert_eq!(pick.select, Some(6));
    }

    #[test]
    fn survival_does_not_fetch_from_the_main_inventory() {
        let mut slots = empty_slots();
        slots[20] = stack(4, 10, 0);
        assert_eq!(
            pick_block(&slots, 0, picked(4, 0, false), false),
            Pick::default()
        );
    }

    #[test]
    fn creative_fills_the_first_free_hotbar_slot() {
        let mut slots = empty_slots();
        slots[0] = stack(1, 1, 0);
        slots[1] = stack(1, 1, 0);
        let pick = pick_block(&slots, 0, picked(4, 0, false), true);
        assert_eq!(pick.select, Some(2));
        assert_eq!(pick.changed, vec![(2, stack(4, 1, 0).unwrap())]);
    }

    #[test]
    fn creative_swaps_a_stack_of_the_main_inventory_in() {
        let mut slots = empty_slots();
        slots[0] = stack(1, 1, 0);
        slots[12] = stack(4, 33, 0);
        let pick = pick_block(&slots, 0, picked(4, 0, false), true);
        // The stack of slot 12 moves to the free slot 1; slot 12 gets the
        // (empty) previous content of that slot.
        assert_eq!(pick.select, Some(1));
        assert_eq!(
            pick.changed,
            vec![(12, ItemStack::EMPTY), (1, stack(4, 33, 0).unwrap())]
        );
    }

    #[test]
    fn creative_replaces_the_selected_slot_when_the_hotbar_is_full() {
        let slots: [Option<ItemStack>; MAIN_SLOTS] =
            std::array::from_fn(|index| (index < HOTBAR).then(|| stack(1, 1, 0)).flatten());
        let pick = pick_block(&slots, 3, picked(4, 0, false), true);
        assert_eq!(pick.select, None);
        assert_eq!(pick.changed, vec![(3, stack(4, 1, 0).unwrap())]);
    }
}

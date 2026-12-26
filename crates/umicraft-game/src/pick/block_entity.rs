// SPDX-License-Identifier: MIT OR Apache-2.0

//! `Ctrl` + pick block: the item with the block entity of the block.
//!
//! The reference writes its client copy of the tile entity
//! (`TileEntity.writeToNBT`). That copy only holds what the server sent (the
//! lines of a sign, the contents of [`UpdateBlockEntity`]) and the initial
//! values otherwise: a chest is copied empty, as in the reference.
//!
//! [`UpdateBlockEntity`]: umicraft_protocol::packets::play::clientbound::update_block_entity::UpdateBlockEntity

use umicraft_protocol::packets::play::ItemStack;
use umicraft_world::{BlockPos, BlockState};

use super::PickedItem;
use crate::items;
use crate::nbt::Nbt;

const SKULL_ITEM: i16 = 397;

/// The compound `TileEntity.writeToNBT` gives for the block at `pos`, `None`
/// for a block without block entity.
///
/// `contents` is the last block entity update of the position, `sign` the last
/// lines of its sign, as JSON.
#[must_use]
pub fn block_entity_nbt(
    block: BlockState,
    pos: BlockPos,
    contents: Option<&Nbt>,
    sign: Option<&[String; 4]>,
) -> Option<Nbt> {
    let id = type_name(block.id())?;
    let mut root = match contents {
        Some(Nbt::Compound(entries)) => Nbt::Compound(entries.clone()),
        _ => initial_values(block.id()),
    };
    match block.id() {
        63 | 68 => write_sign(&mut root, sign),
        140 => name_potted_item(&mut root),
        _ => {}
    }
    root.insert("id", Nbt::String(id.into()));
    root.insert("x", Nbt::Int(pos.x));
    root.insert("y", Nbt::Int(pos.y));
    root.insert("z", Nbt::Int(pos.z));
    Some(root)
}

/// One `picked` item carrying `block_entity` (MCP `Minecraft.func_181036_a`): a
/// skull with an owner keeps only the owner, any other item gets the whole
/// compound and the `(+NBT)` line.
#[must_use]
pub fn stack_with_block_entity(picked: PickedItem, block_entity: Nbt) -> ItemStack {
    let owner = (picked.id == SKULL_ITEM)
        .then(|| block_entity.get("Owner").cloned())
        .flatten();
    let tag = match owner {
        Some(owner) => vec![("SkullOwner".into(), owner)],
        None => {
            let lore = Nbt::List(vec![Nbt::String("(+NBT)".into())]);
            vec![
                ("BlockEntityTag".into(), block_entity),
                ("display".into(), Nbt::Compound(vec![("Lore".into(), lore)])),
            ]
        }
    };
    ItemStack {
        item_id: picked.id,
        stack_size: 1,
        damage: picked.damage,
        nbt: Nbt::Compound(tag).to_root_bytes(),
    }
}

/// The name a block entity is registered with (`TileEntity.addMapping`). The
/// blocks that cannot be picked (spawner, portal, moving piston) are left out.
fn type_name(block_id: u16) -> Option<&'static str> {
    Some(match block_id {
        23 => "Trap",
        25 => "Music",
        54 | 146 => "Chest",
        61 | 62 => "Furnace",
        63 | 68 => "Sign",
        84 => "RecordPlayer",
        116 => "EnchantTable",
        117 => "Cauldron",
        130 => "EnderChest",
        137 => "Control",
        138 => "Beacon",
        140 => "FlowerPot",
        144 => "Skull",
        149 | 150 => "Comparator",
        151 | 178 => "DLDetector",
        154 => "Hopper",
        158 => "Dropper",
        176 | 177 => "Banner",
        _ => return None,
    })
}

/// What a block entity the server never described writes.
fn initial_values(block_id: u16) -> Nbt {
    let items = || ("Items".to_owned(), Nbt::List(Vec::new()));
    let short = |name: &str| (name.to_owned(), Nbt::Short(0));
    Nbt::Compound(match block_id {
        23 | 54 | 146 | 158 => vec![items()],
        25 => vec![("note".into(), Nbt::Byte(0))],
        61 | 62 => vec![
            short("BurnTime"),
            short("CookTime"),
            short("CookTimeTotal"),
            items(),
        ],
        117 => vec![short("BrewTime"), items()],
        149 | 150 => vec![("OutputSignal".into(), Nbt::Int(0))],
        154 => vec![items(), ("TransferCooldown".into(), Nbt::Int(-1))],
        _ => Vec::new(),
    })
}

fn write_sign(root: &mut Nbt, lines: Option<&[String; 4]>) {
    for index in 0..4 {
        let line = lines.map_or("\"\"", |lines| lines[index].as_str());
        root.insert(&format!("Text{}", index + 1), Nbt::String(line.into()));
    }
}

/// The update packet numbers the plant of a flower pot; the saved form, which
/// the item carries, names it.
fn name_potted_item(root: &mut Nbt) {
    let name = root
        .get("Item")
        .and_then(Nbt::as_int)
        .filter(|&id| id > 0)
        .and_then(items::lookup)
        .map_or_else(String::new, |item| format!("minecraft:{}", item.name));
    root.insert("Item", Nbt::String(name));
}

#[cfg(test)]
mod tests {
    use super::*;

    const POS: BlockPos = BlockPos::new(1, 64, -3);

    fn picked(id: i16) -> PickedItem {
        PickedItem {
            id,
            damage: 0,
            has_subtypes: false,
        }
    }

    #[test]
    fn a_plain_block_has_no_block_entity() {
        assert_eq!(
            block_entity_nbt(BlockState::new(1, 0), POS, None, None),
            None
        );
    }

    #[test]
    fn a_sign_keeps_its_lines_and_position() {
        let lines = ["\"a\"", "\"b\"", "\"\"", "\"\""].map(str::to_owned);
        let tag = block_entity_nbt(BlockState::new(63, 0), POS, None, Some(&lines)).unwrap();
        assert_eq!(tag.get("id").and_then(Nbt::as_str), Some("Sign"));
        assert_eq!(tag.get("Text2").and_then(Nbt::as_str), Some("\"b\""));
        assert_eq!(tag.get("z").and_then(Nbt::as_int), Some(-3));
    }

    #[test]
    fn a_chest_is_copied_empty_with_the_nbt_line() {
        let tag = block_entity_nbt(BlockState::new(54, 2), POS, None, None).unwrap();
        let stack = stack_with_block_entity(picked(54), tag);
        let root = Nbt::parse(stack.nbt.as_deref().unwrap()).unwrap();
        let entity = root.get("BlockEntityTag").unwrap();
        assert_eq!(entity.get("Items").and_then(Nbt::as_list), Some(&[][..]));
        let lore = root.get("display").and_then(|display| display.get("Lore"));
        assert_eq!(
            lore.and_then(Nbt::as_list),
            Some(&[Nbt::String("(+NBT)".into())][..])
        );
    }

    #[test]
    fn a_player_skull_only_keeps_its_owner() {
        let owner = Nbt::Compound(vec![("Name".into(), Nbt::String("Someone".into()))]);
        let contents = Nbt::Compound(vec![("Owner".into(), owner.clone())]);
        let tag = block_entity_nbt(BlockState::new(144, 1), POS, Some(&contents), None).unwrap();
        let stack = stack_with_block_entity(picked(SKULL_ITEM), tag);
        let root = Nbt::parse(stack.nbt.as_deref().unwrap()).unwrap();
        assert_eq!(root, Nbt::Compound(vec![("SkullOwner".into(), owner)]));
    }

    #[test]
    fn a_potted_plant_is_named() {
        let contents = Nbt::Compound(vec![("Item".into(), Nbt::Int(38))]);
        let tag = block_entity_nbt(BlockState::new(140, 0), POS, Some(&contents), None).unwrap();
        assert_eq!(
            tag.get("Item").and_then(Nbt::as_str),
            Some("minecraft:red_flower")
        );
    }
}

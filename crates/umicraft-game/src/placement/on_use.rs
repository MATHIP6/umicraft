// SPDX-License-Identifier: MIT OR Apache-2.0

//! `ItemStack.onItemUse` on the client world: what the held item does to the
//! clicked block.
//!
//! `PlayerControllerMP.onPlayerRightClick` runs it right after it sent `Block
//! Placement`. Its answer matters twice: the blocks it sets show at once, and a
//! `true` swings the arm and keeps `Minecraft.rightClickMouse` from sending
//! the use of the item as a second packet. Several items answer `true` and
//! leave the world to the server (`if (worldIn.isRemote) return true`): beds,
//! signs, banners, skulls, hoes, bone meal, spawn eggs. Those are not placed
//! here, exactly as in the reference.

use umicraft_protocol::packets::play::facing::Facing;
use umicraft_protocol::packets::play::item_stack::ItemStack;
use umicraft_world::{BlockPos, BlockState};

use super::support::{has_solid_top, is_fence, is_solid};
use super::{
    block_at, has_replaceable_material, horizontal_index, is_horizontal, is_replaceable,
    merge_slab, offset, opposite, place_in, predict, rotate_y, rule_of, slab_variant, target,
    HeldChange, PlaceClick, Placement, Placer, Rule, DOUBLE_PLANT, HORIZONTALS,
};
use crate::interaction::wire_face;
use crate::items;
use crate::nbt::Nbt;
use crate::shapes::{is_normal_cube, Aabb, BlockSource};

/// What `onItemUse` did when it answered `true`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Used {
    /// The blocks the client sets itself.
    pub placed: Option<Placement>,
    /// What becomes of the held stack.
    pub held: HeldChange,
}

impl Used {
    /// `true`, and the rest is up to the server.
    const LEFT_TO_SERVER: Self = Self {
        placed: None,
        held: HeldChange::Keep,
    };

    /// An item that turned into blocks.
    fn placing(placement: Placement) -> Self {
        Self {
            placed: Some(placement),
            held: HeldChange::Shrink,
        }
    }
}

/// `ItemStack.onItemUse` on the client, `None` when it answers `false`.
///
/// The caller has checked [`can_place_on_side`](super::can_place_on_side)
/// and that no block took the click. `allow_edit` is
/// `PlayerCapabilities.allowEdit`; without it (adventure mode) only the
/// blocks of the item's `CanPlaceOn` list may be built on.
#[must_use]
pub fn use_on_block<W: BlockSource + ?Sized>(
    click: &PlaceClick<'_, W>,
    allow_edit: bool,
) -> Option<Used> {
    let (world, item) = (click.world, click.item);
    if item.stack_size <= 0 {
        return None;
    }
    let (face, clicked) = (wire_face(click.hit.face), click.hit.block);
    let next = offset(clicked, face);
    let state = block_at(world, clicked);
    // `EntityPlayer.canPlayerEdit(pos, side, stack)`.
    let may_edit = |pos: BlockPos| {
        allow_edit || can_place_on(item, block_at(world, offset(pos, opposite(face))))
    };
    let left_to_server = |answer: bool| answer.then_some(Used::LEFT_TO_SERVER);

    if let Some(rule) = rule_of(item.item_id) {
        return use_block_item(click, rule, &may_edit);
    }
    if let Some((block, rule)) = placed_by_item(item.item_id) {
        let pos = target(world, click.hit);
        return may_edit(pos)
            .then(|| place_in(click, block, rule, pos))
            .flatten()
            .map(Used::placing);
    }
    if let Some((crop, soil)) = crop_of(item.item_id) {
        let above = offset(clicked, Facing::Up);
        let sown = face == Facing::Up
            && may_edit(next)
            && state.id() == soil
            && block_at(world, above).is_air();
        return sown.then(|| Used::placing(Placement::one(above, BlockState::new(crop, 0))));
    }
    if let Some(door) = door_of(item.item_id) {
        let pos = target(world, click.hit);
        let fits = face == Facing::Up && may_edit(pos) && door_fits(world, pos);
        return fits.then(|| Used::placing(place_door(world, pos, door, click.placer)));
    }
    match item.item_id {
        // Redstone dust (`ItemRedstone`).
        331 => {
            let pos = target(world, click.hit);
            let below = block_at(world, offset(pos, Facing::Down));
            let fits = may_edit(pos)
                && has_replaceable_material(block_at(world, pos))
                && (has_solid_top(below) || below.id() == 89);
            fits.then(|| Used::placing(Placement::one(pos, BlockState::new(55, 0))))
        }
        // Dyes (`ItemDye`): cocoa beans and bone meal.
        351 if may_edit(next) => match item.damage {
            3 => plant_cocoa(world, state, next, face),
            15 => left_to_server(takes_bone_meal(world, clicked)),
            _ => None,
        },
        // Flint and steel sets the fire itself and wears out on the server.
        259 if may_edit(next) => Some(Used {
            placed: block_at(world, next)
                .is_air()
                .then(|| Placement::one(next, BlockState::new(51, 0))),
            held: HeldChange::Keep,
        }),
        // Hoes: grass, dirt and coarse dirt under an empty cell.
        290..=294 => left_to_server(
            may_edit(next)
                && face != Facing::Down
                && block_at(world, offset(clicked, Facing::Up)).is_air()
                && (state.id() == 2 || (state.id() == 3 && state.metadata() < 2)),
        ),
        // Bed, spawn egg, fire charge: `true` before any check.
        355 | 383 | 385 => Some(Used::LEFT_TO_SERVER),
        // Sign and banner.
        323 | 425 => left_to_server(
            face != Facing::Down
                && is_solid(state)
                && may_edit(next)
                && has_replaceable_material(block_at(world, next))
                && !touches_cactus(world, next),
        ),
        // Skull.
        397 => {
            let pos = target(world, click.hit);
            left_to_server(
                face != Facing::Down
                    && (pos == clicked || is_solid(state))
                    && may_edit(pos)
                    && has_replaceable_material(block_at(world, pos)),
            )
        }
        // Painting and item frame.
        321 | 389 => left_to_server(is_horizontal(face) && may_edit(next)),
        // Lead on a fence, which the block only leaves to the item when the
        // player sneaks.
        420 => left_to_server(is_fence(state)),
        // Eye of ender on an empty portal frame.
        381 => left_to_server(may_edit(next) && state.id() == 120 && state.metadata() & 4 == 0),
        // Record in an empty jukebox.
        2256..=2267 => left_to_server(state.id() == 84 && state.metadata() == 0),
        // Minecarts on a rail.
        328 | 342 | 343 | 407 | 408 | 422 => {
            matches!(state.id(), 27 | 28 | 66 | 157).then_some(Used {
                placed: None,
                held: HeldChange::Shrink,
            })
        }
        // Armour stand.
        416 => {
            let pos = target(world, click.hit);
            let fits =
                face != Facing::Down && may_edit(pos) && armor_stand_fits(world, pos, click.placer);
            fits.then_some(Used {
                placed: None,
                held: HeldChange::Shrink,
            })
        }
        _ => None,
    }
}

/// `ItemBlock.onItemUse` and its `ItemSlab` and `ItemSnow` overrides.
fn use_block_item<W: BlockSource + ?Sized>(
    click: &PlaceClick<'_, W>,
    rule: Rule,
    may_edit: &impl Fn(BlockPos) -> bool,
) -> Option<Used> {
    if !may_edit(target(click.world, click.hit)) {
        return None;
    }
    if let Some(placement) = predict(click) {
        return Some(Used::placing(placement));
    }
    // `ItemSlab.onItemUse` answers `true` for a merge an entity refuses.
    let refused_merge = match rule {
        Rule::Slab(double, variants) => {
            merge_slab(click, double, slab_variant(click.item.damage, variants)).is_some()
        }
        _ => false,
    };
    // So does `ItemBlock` for a cell above the world, which `setBlockState`
    // refuses.
    let outside = !(0..256).contains(&target(click.world, click.hit).y);
    (refused_merge || outside).then_some(Used::LEFT_TO_SERVER)
}

/// `ItemStack.canPlaceOn`: whether the `CanPlaceOn` list names the block.
pub(super) fn can_place_on(item: &ItemStack, block: BlockState) -> bool {
    let Some(root) = item.nbt.as_deref().and_then(|nbt| Nbt::parse(nbt).ok()) else {
        return false;
    };
    root.get("CanPlaceOn")
        .and_then(Nbt::as_list)
        .unwrap_or_default()
        .iter()
        .filter_map(Nbt::as_str)
        .any(|name| items::block_id_from_name(name) == Some(block.id()))
}

/// The items that place another block than their own id with the checks of a
/// block item (`ItemReed`): the block and its rule.
fn placed_by_item(item_id: i16) -> Option<(u16, Rule)> {
    Some(match item_id {
        287 => (132, Rule::Plain),     // string, tripwire
        338 => (83, Rule::SugarCane),  // sugar cane
        354 => (92, Rule::Cake),       // cake
        356 => (93, Rule::Diode),      // repeater
        379 => (117, Rule::Plain),     // brewing stand
        380 => (118, Rule::Plain),     // cauldron
        390 => (140, Rule::FlowerPot), // flower pot
        404 => (149, Rule::Diode),     // comparator
        _ => return None,
    })
}

/// The crop an item sows and the soil it needs (`ItemSeeds`, `ItemSeedFood`).
fn crop_of(item_id: i16) -> Option<(u16, u16)> {
    const FARMLAND: u16 = 60;
    const SOUL_SAND: u16 = 88;
    Some(match item_id {
        295 => (59, FARMLAND),   // wheat
        361 => (104, FARMLAND),  // pumpkin
        362 => (105, FARMLAND),  // melon
        391 => (141, FARMLAND),  // carrot
        392 => (142, FARMLAND),  // potato
        372 => (115, SOUL_SAND), // nether wart
        _ => return None,
    })
}

/// The door block of a door item.
fn door_of(item_id: i16) -> Option<u16> {
    Some(match item_id {
        324 => 64,                               // oak
        330 => 71,                               // iron
        427..=431 => item_id as u16 - 427 + 193, // spruce to dark oak
        _ => return None,
    })
}

/// `BlockDoor.canPlaceBlockAt`: a solid top below and room for both halves.
fn door_fits<W: BlockSource + ?Sized>(world: &W, pos: BlockPos) -> bool {
    pos.y < 255
        && has_solid_top(block_at(world, offset(pos, Facing::Down)))
        && has_replaceable_material(block_at(world, pos))
        && has_replaceable_material(block_at(world, offset(pos, Facing::Up)))
}

/// `ItemDoor.placeDoor`: the door faces along the player's view; its hinge goes
/// to the side with the most support, or away from a door it pairs with.
fn place_door<W: BlockSource + ?Sized>(
    world: &W,
    pos: BlockPos,
    door: u16,
    placer: Option<&Placer<'_>>,
) -> Placement {
    let facing = placer.map_or(Facing::South, Placer::horizontal_facing);
    let clockwise = rotate_y(facing);
    let beside = |side: Facing| {
        let low = offset(pos, side);
        [low, offset(low, Facing::Up)].map(|cell| block_at(world, cell))
    };
    let (right, left) = (beside(clockwise), beside(opposite(clockwise)));
    let cubes = |cells: [BlockState; 2]| {
        cells
            .into_iter()
            .filter(|state| is_normal_cube(*state))
            .count()
    };
    let paired = |cells: [BlockState; 2]| cells.into_iter().any(|state| state.id() == door);
    let hinge_right = (paired(left) && !paired(right)) || cubes(right) > cubes(left);
    // `BlockDoor.getMetaFromState`.
    Placement::two(
        (
            offset(pos, Facing::Up),
            BlockState::new(door, 8 | u8::from(hinge_right)),
        ),
        (pos, BlockState::new(door, horizontal_index(clockwise))),
    )
}

/// `ItemDye.onItemUse` with cocoa beans: on the side of a jungle log. A cell
/// that is taken still answers `true`.
fn plant_cocoa<W: BlockSource + ?Sized>(
    world: &W,
    log: BlockState,
    next: BlockPos,
    face: Facing,
) -> Option<Used> {
    if log.id() != 17 || log.metadata() & 3 != 3 || !is_horizontal(face) {
        return None;
    }
    if !block_at(world, next).is_air() {
        return Some(Used::LEFT_TO_SERVER);
    }
    let cocoa = BlockState::new(127, horizontal_index(opposite(face)));
    Some(Used::placing(Placement::one(next, cocoa)))
}

/// `IGrowable.canGrow` of the clicked block, which is all `applyBonemeal`
/// asks on the client.
fn takes_bone_meal<W: BlockSource + ?Sized>(world: &W, pos: BlockPos) -> bool {
    let state = block_at(world, pos);
    let meta = state.metadata();
    match state.id() {
        // Grass, sapling, mushrooms.
        2 | 6 | 39 | 40 => true,
        // Tall grass, but not the shrub.
        31 => meta != 0,
        // Crops and stems that are not grown.
        59 | 104 | 105 | 141 | 142 => meta < 7,
        127 => meta >> 2 < 2,
        // A double plant that is not tall grass or a large fern.
        DOUBLE_PLANT => !is_replaceable(world, pos),
        _ => false,
    }
}

/// `BlockContainer.func_181087_e`: a cactus beside the cell keeps signs and
/// banners out.
fn touches_cactus<W: BlockSource + ?Sized>(world: &W, pos: BlockPos) -> bool {
    HORIZONTALS
        .into_iter()
        .any(|side| block_at(world, offset(pos, side)).id() == 81)
}

/// `ItemArmorStand.onItemUse`: two free cells without any entity.
fn armor_stand_fits<W: BlockSource + ?Sized>(
    world: &W,
    pos: BlockPos,
    placer: Option<&Placer<'_>>,
) -> bool {
    let free = |cell: BlockPos| is_replaceable(world, cell);
    let origin = glam::DVec3::new(f64::from(pos.x), f64::from(pos.y), f64::from(pos.z));
    let room = Aabb::new(origin, origin + glam::DVec3::new(1.0, 2.0, 1.0));
    free(pos)
        && free(offset(pos, Facing::Up))
        && !placer.is_some_and(|placer| placer.obstructs(&room))
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: MIT OR Apache-2.0

//! Where a block may be placed: the `canPlaceBlockAt` and
//! `canPlaceBlockOnSide` overrides of the MCP block classes, and the
//! properties of the neighbours they look at.

use umicraft_protocol::packets::play::facing::Facing;
use umicraft_world::{BlockPos, BlockState};

use super::{block_at, is_horizontal, offset, opposite, Rule, HORIZONTALS, SNOW_LAYER};
use crate::shapes::{is_normal_cube, is_stairs, BlockSource};

/// `Blocks.water`, the still water a lily pad floats on.
const STILL_WATER: u16 = 9;
/// `Blocks.dirt`; metadata 2 is podzol.
const DIRT: u16 = 3;
/// The light a mushroom does not stand on ordinary ground
/// (`BlockMushroom.canBlockStay`).
const MUSHROOM_LIGHT: u8 = 13;

/// `Material.isSolid` of a block: false for air, liquids, fire, portals and
/// the `MaterialLogic` blocks (plants, vines, circuits, carpet, snow layer).
pub(super) fn is_solid(state: BlockState) -> bool {
    !matches!(
        state.id(),
        0 | 6
            | 8..=11
            | 27
            | 28
            | 31
            | 32
            | 37..=40
            | 50
            | 51
            | 55
            | 59
            | 65
            | 66
            | 69
            | 75..=78
            | 83
            | 90
            | 93
            | 94
            | 104..=106
            | 111
            | 115
            | 119
            | 127
            | 131
            | 132
            | 140..=144
            | 149
            | 150
            | 157
            | 171
            | 175
    )
}

/// The block's `canReplace` (`canPlaceBlockOnSide`, by default
/// `canPlaceBlockAt`) on top of the replaceable material.
pub(super) fn can_place_at<W: BlockSource + ?Sized>(
    world: &W,
    rule: Rule,
    block: u16,
    pos: BlockPos,
    side: Facing,
) -> bool {
    let below = BlockPos::new(pos.x, pos.y - 1, pos.z);
    match rule {
        // `BlockPumpkin.canPlaceBlockAt`.
        Rule::Pumpkin => has_solid_top(block_at(world, below)),
        // `BlockFenceGate.canPlaceBlockAt`.
        Rule::FenceGate => is_solid(block_at(world, below)),
        // `BlockTrapDoor.canPlaceBlockOnSide`.
        Rule::Trapdoor => {
            is_horizontal(side) && holds_trapdoor(block_at(world, offset(pos, opposite(side))))
        }
        // `BlockCarpet.canBlockStay`.
        Rule::Carpet => !block_at(world, below).is_air(),
        // `BlockTorch.canPlaceBlockAt`: any of up, north, south, west, east.
        Rule::Torch => [
            Facing::Up,
            Facing::North,
            Facing::South,
            Facing::West,
            Facing::East,
        ]
        .into_iter()
        .any(|facing| torch_holds(world, pos, facing)),
        // `BlockLadder.canPlaceBlockAt`: a normal cube west, east, north or south.
        Rule::Ladder => [Facing::West, Facing::East, Facing::North, Facing::South]
            .into_iter()
            .any(|facing| is_normal_cube(block_at(world, offset(pos, facing)))),
        Rule::Chest => chest_fits(world, block, pos),
        // `BlockBush.canPlaceBlockAt`.
        Rule::Plant(_) => is_soil(block_at(world, below)),
        // `BlockDeadBush.canPlaceBlockOn`: sand, hardened clay, dirt.
        Rule::DeadBush => matches!(block_at(world, below).id(), 12 | 172 | 159 | 3),
        Rule::Mushroom => mushroom_stays(world, pos),
        // `BlockDoublePlant.canPlaceBlockAt`: room for the upper half.
        Rule::DoublePlant => {
            is_soil(block_at(world, below)) && block_at(world, offset(pos, Facing::Up)).is_air()
        }
        // `BlockLilyPad.canPlaceBlockOn`: `Blocks.water`, the still one.
        Rule::LilyPad => block_at(world, below).id() == STILL_WATER,
        Rule::Cactus => cactus_stays(world, pos),
        Rule::SugarCane => sugar_cane_stays(world, pos),
        Rule::Vine => vine_holds(world, pos, side),
        Rule::SnowLayer => holds_snow(block_at(world, below)),
        // `BlockRailBase`, `BlockRedstoneDiode` and `BlockFlowerPot`.
        Rule::Rail | Rule::Diode | Rule::FlowerPot => has_solid_top(block_at(world, below)),
        // `BlockBasePressurePlate.canBePlacedOn`: a solid top or a fence.
        Rule::PressurePlate => {
            let support = block_at(world, below);
            has_solid_top(support) || is_fence(support)
        }
        // `BlockButton.canPlaceBlockOnSide` and `BlockLever`: the clicked side.
        Rule::Button | Rule::Lever => {
            let support = block_at(world, offset(pos, opposite(side)));
            if side == Facing::Up {
                has_solid_top(support)
            } else {
                is_normal_cube(support)
            }
        }
        // `BlockTripWireHook.canPlaceBlockOnSide`.
        Rule::TripwireHook => {
            is_horizontal(side) && is_normal_cube(block_at(world, offset(pos, opposite(side))))
        }
        // `BlockCake.canBlockStay`.
        Rule::Cake => is_solid(block_at(world, below)),
        _ => true,
    }
}

/// `World.doesBlockHaveSolidTopSurface`: an opaque full cube, a top stair or
/// slab, a hopper, or a snow layer of seven layers.
pub(super) fn has_solid_top(state: BlockState) -> bool {
    let meta = state.metadata();
    match state.id() {
        id if is_stairs(id) => meta & 4 != 0,
        44 | 126 | 182 => meta & 8 != 0,
        154 => true,
        SNOW_LAYER => meta & 7 == 6,
        // An opaque full cube: the normal cubes and the redstone block.
        152 => true,
        _ => is_normal_cube(state),
    }
}

/// `BlockTrapDoor.isValidSupportBlock`: an opaque full cube, glowstone, a
/// slab or a stair.
fn holds_trapdoor(state: BlockState) -> bool {
    let id = state.id();
    is_normal_cube(state)
        || matches!(id, 89 | 152 | 43 | 44 | 125 | 126 | 181 | 182)
        || is_stairs(id)
}

/// `BlockTorch.canPlaceAt`: a torch facing `facing` hangs on a normal cube
/// behind it, or stands on a block it can stand on.
pub(super) fn torch_holds<W: BlockSource + ?Sized>(
    world: &W,
    pos: BlockPos,
    facing: Facing,
) -> bool {
    let support = block_at(world, offset(pos, opposite(facing)));
    (is_horizontal(facing) && is_normal_cube(support))
        || (facing == Facing::Up && torch_stands_on(support))
}

/// `BlockTorch.canPlaceOn`: a solid top, a fence, glass, a wall or stained glass.
fn torch_stands_on(state: BlockState) -> bool {
    has_solid_top(state) || matches!(state.id(), 20 | 85 | 95 | 113 | 139 | 188..=192)
}

/// `BlockChest.canPlaceBlockAt`: at most one chest beside the cell, and that
/// chest not already double.
fn chest_fits<W: BlockSource + ?Sized>(world: &W, block: u16, pos: BlockPos) -> bool {
    let mut beside = 0;
    for facing in [Facing::West, Facing::East, Facing::North, Facing::South] {
        let next = offset(pos, facing);
        if block_at(world, next).id() == block {
            let double = HORIZONTALS
                .into_iter()
                .any(|side| block_at(world, offset(next, side)).id() == block);
            if double {
                return false;
            }
            beside += 1;
        }
    }
    beside <= 1
}

/// `BlockBush.canPlaceBlockOn`: grass, dirt or farmland.
fn is_soil(state: BlockState) -> bool {
    matches!(state.id(), 2 | 3 | 60)
}

/// `instanceof BlockFence`.
pub(super) fn is_fence(state: BlockState) -> bool {
    matches!(state.id(), 85 | 113 | 188..=192)
}

/// `Block.isFullBlock`, the `isOpaqueCube` of the block when it is built. The
/// normal cubes but the spawner, the slime block, the barrier and the end
/// portal frame, plus the opaque cubes that are no normal cube: TNT, leaves
/// (opaque until the graphics option is read), glowstone, the redstone block and
/// the sea lantern.
fn is_full_block(state: BlockState) -> bool {
    match state.id() {
        52 | 120 | 165 | 166 => false,
        18 | 46 | 89 | 152 | 161 | 169 => true,
        _ => is_normal_cube(state),
    }
}

/// `BlockMushroom.canBlockStay`: on mycelium and podzol, or on a full block in
/// dim light.
fn mushroom_stays<W: BlockSource + ?Sized>(world: &W, pos: BlockPos) -> bool {
    let ground = block_at(world, offset(pos, Facing::Down));
    match (ground.id(), ground.metadata()) {
        (110, _) | (DIRT, 2) => true,
        _ => world.light(pos.x, pos.y, pos.z) < MUSHROOM_LIGHT && is_full_block(ground),
    }
}

/// `BlockCactus.canBlockStay`: on sand or a cactus, nothing solid beside it.
fn cactus_stays<W: BlockSource + ?Sized>(world: &W, pos: BlockPos) -> bool {
    HORIZONTALS
        .into_iter()
        .all(|side| !is_solid(block_at(world, offset(pos, side))))
        && matches!(block_at(world, offset(pos, Facing::Down)).id(), 12 | 81)
}

/// `BlockReed.canPlaceBlockAt`: on another cane, or on grass, dirt or sand
/// that touches water.
fn sugar_cane_stays<W: BlockSource + ?Sized>(world: &W, pos: BlockPos) -> bool {
    let below = offset(pos, Facing::Down);
    match block_at(world, below).id() {
        83 => true,
        2 | 3 | 12 => HORIZONTALS
            .into_iter()
            .any(|side| matches!(block_at(world, offset(below, side)).id(), 8 | 9)),
        _ => false,
    }
}

/// `BlockVine.canPlaceBlockOnSide`: a full cube behind the clicked side, or
/// above when the top of a block was clicked. A ceiling never takes vines.
fn vine_holds<W: BlockSource + ?Sized>(world: &W, pos: BlockPos, side: Facing) -> bool {
    let support = match side {
        Facing::Down => return false,
        Facing::Up => offset(pos, Facing::Up),
        wall => offset(pos, opposite(wall)),
    };
    let state = block_at(world, support);
    // `isFullCube` with a material that blocks movement: the normal cubes and
    // the translucent or powering full cubes.
    is_normal_cube(state) || matches!(state.id(), 18 | 46 | 79 | 89 | 152 | 161 | 169)
}

/// `BlockSnow.canPlaceBlockAt`: leaves, a pile of seven layers or more, or an
/// opaque cube; ice and packed ice refuse it.
fn holds_snow(state: BlockState) -> bool {
    match state.id() {
        79 | 174 => false,
        SNOW_LAYER => state.metadata() & 7 >= 6,
        _ => is_full_block(state),
    }
}

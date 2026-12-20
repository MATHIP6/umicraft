// SPDX-License-Identifier: MIT OR Apache-2.0

//! What the blocks around the player do to its movement, beyond their
//! collision boxes: water and its current, lava, ladders and vines, cobwebs
//! and soul sand (ADR-0017).
//!
//! Each query reads the block at the position the reference reads it, so
//! the client and the server agree on which rules apply in a tick.

use glam::DVec3;

use umicraft_world::fluid::{self, Liquid};
use umicraft_world::BlockPos;

use crate::collision;
use crate::physics::Player;
use crate::shapes::{Aabb, BlockSource};

/// The ladder block id.
const LADDER: u16 = 65;

/// The vine block id.
const VINE: u16 = 106;

/// The cobweb block id.
const COBWEB: u16 = 30;

/// The soul sand block id.
const SOUL_SAND: u16 = 88;

/// The factor soul sand applies to the horizontal motion
/// (MCP `BlockSoulSand.java:31`).
const SOUL_SAND_FACTOR: f64 = 0.4;

/// Whether the player is on a ladder or a vine: the block at the feet,
/// `(floor(x), floor(minY), floor(z))` (MCP `EntityLivingBase.isOnLadder`,
/// line 1126).
pub fn is_on_ladder<S: BlockSource + ?Sized>(player: &Player, world: &S) -> bool {
    let block = world.block(
        player.position.x.floor() as i32,
        player.position.y.floor() as i32,
        player.position.z.floor() as i32,
    );
    matches!(block.id(), LADDER | VINE)
}

/// The blocks the player overlaps act on it after a move.
///
/// MCP `Entity.doBlockCollisions` (line 943) calls
/// `onEntityCollidedWithBlock` for every block between the corners of the box
/// shrunk by 0.001: a cobweb slows the next move (`BlockWeb`, through
/// `Entity.setInWeb`), soul sand slows the horizontal motion
/// (`BlockSoulSand.java:29`).
pub fn collide_with_blocks<S: BlockSource + ?Sized>(player: &mut Player, world: &S) {
    let bounds = player.bounding_box();
    let low = bounds.min + DVec3::splat(0.001);
    let high = bounds.max - DVec3::splat(0.001);
    for x in low.x.floor() as i32..=high.x.floor() as i32 {
        for y in low.y.floor() as i32..=high.y.floor() as i32 {
            for z in low.z.floor() as i32..=high.z.floor() as i32 {
                match world.block(x, y, z).id() {
                    COBWEB => player.in_web = true,
                    SOUL_SAND => {
                        player.velocity.x *= SOUL_SAND_FACTOR;
                        player.velocity.z *= SOUL_SAND_FACTOR;
                    }
                    _ => {}
                }
            }
        }
    }
}

/// How strongly the current pushes the player per tick
/// (MCP `World.handleMaterialAcceleration`, line 2125).
const CURRENT_PUSH: f64 = 0.014;

/// How far `Entity.handleWaterMovement` pulls the top and the bottom of the
/// box in before the water scan: the `float` 0.4 widened to `double`
/// (MCP `Entity.java:1103`, `expand(0.0D, -0.4000000059604645D, 0.0D)`).
const WATER_SCAN_DEPTH: f64 = 0.400_000_005_960_464_5;

/// How far the box is contracted on every side after that
/// (MCP `Entity.java:1103`, `contract(0.001D, 0.001D, 0.001D)`).
const WATER_SCAN_INSET: f64 = 0.001;

/// The box `Entity.handleWaterMovement` scans for water: `bounds` pulled in
/// by [`WATER_SCAN_DEPTH`] vertically, then by [`WATER_SCAN_INSET`] on
/// every side.
///
/// The two steps round like the reference, and each one rebuilds the box
/// from its corners, as the `AxisAlignedBB` constructor does: a box less
/// than 0.8 tall turns inside out and is reordered, which moves the scanned
/// range of a small object (MCP `AxisAlignedBB.java:23`).
#[must_use]
pub fn water_scan_bounds(bounds: Aabb) -> Aabb {
    let depth = DVec3::new(0.0, WATER_SCAN_DEPTH, 0.0);
    let pulled = Aabb::new(bounds.min + depth, bounds.max - depth);
    let inset = DVec3::splat(WATER_SCAN_INSET);
    Aabb::new(pulled.min + inset, pulled.max - inset)
}

/// Scans the water in `scan` the way `World.handleMaterialAcceleration`
/// does (line 2077).
///
/// The water blocks that overlap the box count when the top of the scanned
/// range reaches their surface. Returns `None` when there is none, else the
/// push of the current: the flow directions of those blocks summed,
/// normalised and scaled to 0.014 (zero in still water). The caller applies
/// the push only to an entity the water pushes (`Entity.isPushedByWater`).
pub fn water_current<S: BlockSource + ?Sized>(scan: Aabb, world: &S) -> Option<DVec3> {
    let (min, max) = (scan.min, scan.max);
    let top = (max.y + 1.0).floor() as i32;
    let mut in_water = false;
    let mut current = DVec3::ZERO;
    for x in min.x.floor() as i32..(max.x + 1.0).floor() as i32 {
        for y in min.y.floor() as i32..top {
            for z in min.z.floor() as i32..(max.z + 1.0).floor() as i32 {
                let state = world.block(x, y, z);
                if !Liquid::Water.contains(state) {
                    continue;
                }
                // The reference compares the scan bound, not the box top.
                let surface = (y + 1) as f32 - fluid::height_percent(state.metadata());
                if f64::from(top) >= f64::from(surface) {
                    in_water = true;
                    let at = |pos: BlockPos| world.block(pos.x, pos.y, pos.z);
                    current += DVec3::from(fluid::flow_vector(
                        Liquid::Water,
                        BlockPos::new(x, y, z),
                        at,
                    ));
                }
            }
        }
    }
    in_water.then(|| DVec3::from(fluid::normalize(current.to_array())) * CURRENT_PUSH)
}

/// Whether the player is in water, pushing it along the current.
///
/// MCP `Entity.handleWaterMovement` (line 1101): the box of
/// [`water_scan_bounds`] is scanned by [`water_current`]. A flying player is
/// in the water but the current leaves it alone
/// (`EntityPlayer.isPushedByWater`, line 2299).
pub fn handle_water_movement<S: BlockSource + ?Sized>(player: &mut Player, world: &S) -> bool {
    match water_current(water_scan_bounds(player.bounding_box()), world) {
        Some(push) => {
            if !player.flying {
                player.velocity += push;
            }
            true
        }
        None => false,
    }
}

/// How far `Entity.isInLava` pulls the box in: the `float` 0.1 and 0.4
/// widened to `double` (MCP `Entity.java:1208`).
const LAVA_SCAN_INSET: DVec3 = DVec3::new(
    0.100_000_001_490_116_12,
    WATER_SCAN_DEPTH,
    0.100_000_001_490_116_12,
);

/// Whether any lava overlaps the box pulled in by [`LAVA_SCAN_INSET`]
/// (MCP `Entity.isInLava`, line 1206, through `World.isMaterialInBB`).
pub fn is_in_lava<S: BlockSource + ?Sized>(player: &Player, world: &S) -> bool {
    let bounds = player.bounding_box();
    let min = bounds.min + LAVA_SCAN_INSET;
    let max = bounds.max - LAVA_SCAN_INSET;
    for x in min.x.floor() as i32..(max.x + 1.0).floor() as i32 {
        for y in min.y.floor() as i32..(max.y + 1.0).floor() as i32 {
            for z in min.z.floor() as i32..(max.z + 1.0).floor() as i32 {
                if Liquid::Lava.contains(world.block(x, y, z)) {
                    return true;
                }
            }
        }
    }
    false
}

/// Whether the player's box moved by `offset` neither collides with a block
/// nor touches a liquid (MCP `Entity.isOffsetPositionInLiquid`, line 571,
/// whose name says the opposite of what it checks).
pub fn is_free_of_blocks_and_liquid<S: BlockSource + ?Sized>(
    player: &Player,
    offset: DVec3,
    world: &S,
) -> bool {
    let bounds = player.bounding_box().offset(offset);
    !collision::any_collision(bounds, world) && !touches_liquid(bounds, world)
}

/// `World.isAnyLiquid` (line 2012): any water or lava between the floored
/// corners of the box, both included.
fn touches_liquid<S: BlockSource + ?Sized>(bounds: Aabb, world: &S) -> bool {
    for x in bounds.min.x.floor() as i32..=bounds.max.x.floor() as i32 {
        for y in bounds.min.y.floor() as i32..=bounds.max.y.floor() as i32 {
            for z in bounds.min.z.floor() as i32..=bounds.max.z.floor() as i32 {
                if Liquid::of(world.block(x, y, z)).is_some() {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MCP `Entity.java:1103` pulls the box in by the `float` 0.4, not the
    /// `double` 0.4.
    #[test]
    fn the_scan_pulls_the_box_in_by_the_float_0_4() {
        let player = Aabb::new(DVec3::new(0.2, 10.0, 0.2), DVec3::new(0.8, 11.8, 0.8));
        let scan = water_scan_bounds(player);
        assert_eq!(scan.min.y, 10.0 + 0.400_000_005_960_464_5 + 0.001);
        assert_eq!(scan.max.y, 11.8 - 0.400_000_005_960_464_5 - 0.001);
        assert_eq!(scan.min.x, 0.2 + 0.001);
    }

    /// Regression: MCP `Entity.java:1208` pulls the box in by the `float`
    /// 0.4, so feet a hair less than 0.4 above the top of a lava block are
    /// already out of it.
    #[test]
    fn the_lava_scan_pulls_the_box_in_by_the_float_0_4() {
        struct LavaBelow;
        impl BlockSource for LavaBelow {
            fn block(&self, _x: i32, y: i32, _z: i32) -> umicraft_world::BlockState {
                umicraft_world::BlockState::new(if y < 10 { 11 } else { 0 }, 0)
            }
        }
        let player = Player::new(DVec3::new(0.5, 9.599_999_997, 0.5));
        assert!(!is_in_lava(&player, &LavaBelow));
        let player = Player::new(DVec3::new(0.5, 9.599_999, 0.5));
        assert!(is_in_lava(&player, &LavaBelow));
    }

    /// Regression: a box less than 0.8 tall turns inside out when pulled in,
    /// and the `AxisAlignedBB` constructor reorders it before the inset
    /// (MCP `AxisAlignedBB.java:23`), so the scan reaches one block higher
    /// than the raw corners would.
    #[test]
    fn a_short_box_is_reordered_before_the_inset() {
        let object = Aabb::new(DVec3::new(0.4, 62.7, 0.4), DVec3::new(0.65, 62.95, 0.65));
        let scan = water_scan_bounds(object);
        assert!(scan.min.y < scan.max.y);
        assert!((scan.min.y - 62.551).abs() < 1e-6, "{}", scan.min.y);
        assert!((scan.max.y - 63.099).abs() < 1e-6, "{}", scan.max.y);
    }
}

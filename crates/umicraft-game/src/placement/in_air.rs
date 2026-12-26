// SPDX-License-Identifier: MIT OR Apache-2.0

//! The items that change the world through `Item.onItemRightClick`: they aim
//! with a ray of their own, which may stop at liquids, and the reference runs
//! them on the client world too.

use glam::DVec3;
use umicraft_protocol::packets::play::facing::Facing;
use umicraft_protocol::packets::play::item_stack::ItemStack;
use umicraft_world::{BlockPos, BlockState};

use super::on_use::can_place_on;
use super::support::is_solid;
use super::{block_at, offset, HeldChange, Placement, Used};
use crate::interaction::wire_face;
use crate::raycast::{raycast_liquids, raycast_where};
use crate::shapes::{shape_of, BlockSource};

/// The reach of the items, whatever the gamemode
/// (`Item.getMovingObjectPositionFromPlayer`).
const ITEM_REACH: f64 = 5.0;

const LILY_PAD: i16 = 111;
const BUCKET: i16 = 325;
const WATER_BUCKET: i16 = 326;
const LAVA_BUCKET: i16 = 327;

/// The use of an item that is not a click on a block.
#[derive(Debug)]
pub struct AirUse<'a, W: ?Sized> {
    /// The loaded world.
    pub world: &'a W,
    /// The held item.
    pub item: &'a ItemStack,
    /// The eye of the player.
    pub eye: DVec3,
    /// The unit vector the player looks along.
    pub look: DVec3,
    /// `PlayerCapabilities.allowEdit`: false in adventure mode.
    pub allow_edit: bool,
    /// `WorldProvider.doesWaterVaporize`: true in the Nether.
    pub water_vaporizes: bool,
}

/// `Item.onItemRightClick` of a lily pad or a bucket on the client, `None` when
/// it changes nothing.
#[must_use]
pub fn use_in_air<W: BlockSource + ?Sized>(use_: &AirUse<'_, W>) -> Option<Used> {
    match use_.item.item_id {
        LILY_PAD => place_lily_pad(use_),
        BUCKET => fill_bucket(use_),
        WATER_BUCKET => empty_bucket(use_, 8),
        LAVA_BUCKET => empty_bucket(use_, 10),
        _ => None,
    }
}

impl<W: BlockSource + ?Sized> AirUse<'_, W> {
    /// `EntityPlayer.canPlayerEdit` of the cell beside `clicked`, which looks
    /// back at `clicked`.
    fn may_edit(&self, clicked: BlockPos) -> bool {
        self.allow_edit || can_place_on(self.item, block_at(self.world, clicked))
    }

    /// The source block the liquid ray stops at, if the player may edit there.
    fn liquid_source(&self) -> Option<(BlockPos, BlockState)> {
        let hit = raycast_liquids(self.eye, self.look, ITEM_REACH, self.world)?;
        let state = block_at(self.world, hit.block);
        let source = matches!(state.id(), 8..=11) && state.metadata() == 0;
        (source && self.may_edit(hit.block)).then_some((hit.block, state))
    }
}

/// `ItemLilyPad.onItemRightClick`: on a water source under an empty cell.
fn place_lily_pad<W: BlockSource + ?Sized>(use_: &AirUse<'_, W>) -> Option<Used> {
    let (water, state) = use_.liquid_source()?;
    let above = offset(water, Facing::Up);
    let fits = matches!(state.id(), 8 | 9) && above.y < 256 && block_at(use_.world, above).is_air();
    fits.then(|| Used {
        placed: Some(Placement::one(above, BlockState::new(111, 0))),
        held: HeldChange::Shrink,
    })
}

/// `ItemBucket.onItemRightClick` of an empty bucket: the source disappears. The
/// full bucket of a stack of several goes wherever the server finds room.
fn fill_bucket<W: BlockSource + ?Sized>(use_: &AirUse<'_, W>) -> Option<Used> {
    let (source, state) = use_.liquid_source()?;
    let filled = if matches!(state.id(), 8 | 9) {
        WATER_BUCKET
    } else {
        LAVA_BUCKET
    };
    Some(Used {
        placed: Some(Placement::one(source, BlockState::AIR)),
        held: if use_.item.stack_size > 1 {
            HeldChange::Shrink
        } else {
            HeldChange::Replace(filled)
        },
    })
}

/// `ItemBucket.onItemRightClick` of a full bucket and `tryPlaceContainedLiquid`:
/// the liquid takes the cell beside the first block with a collision box,
/// unless that cell is solid. Water put in the Nether is lost.
fn empty_bucket<W: BlockSource + ?Sized>(use_: &AirUse<'_, W>, liquid: u16) -> Option<Used> {
    let world = use_.world;
    let hit = raycast_where(use_.eye, use_.look, ITEM_REACH, world, |state, cell| {
        !matches!(state.id(), 0 | 8..=11) && !shape_of(state, world, cell).boxes().is_empty()
    })?;
    let cell = offset(hit.block, wire_face(hit.face));
    if !use_.may_edit(hit.block) || is_solid(block_at(world, cell)) {
        return None;
    }
    let vaporizes = liquid == 8 && use_.water_vaporizes;
    let placed = (!vaporizes && (0..256).contains(&cell.y))
        .then(|| Placement::one(cell, BlockState::new(liquid, 0)));
    Some(Used {
        placed,
        held: HeldChange::Replace(BUCKET),
    })
}

#[cfg(test)]
mod tests;

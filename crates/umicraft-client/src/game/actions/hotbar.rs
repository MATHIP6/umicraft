// SPDX-License-Identifier: MIT OR Apache-2.0

//! The hotbar: slot selection, its sync with the server and pick-block.

use umicraft_game::combat::Pointed;
use umicraft_game::entity::EntityId;
use umicraft_game::gamemode::GameMode;
use umicraft_game::nbt::Nbt;
use umicraft_game::pick::{
    block_entity_nbt, pick_block as pick_in, picked_entity, picked_item, stack_with_block_entity,
    PickedItem,
};
use umicraft_protocol::packets::play::ItemStack;
use umicraft_world::BlockPos;

use crate::game::combat;
use crate::game::commands::CommandQueue;
use crate::game::state::Game;
use crate::input::PickKind;
use crate::network::ClientCommand;

/// Picks the targeted block or entity into the hotbar (the middle button).
///
/// MCP `Minecraft.middleClickMouse`: the hotbar slot that holds the item is
/// selected; a creative player gets the item in the first free slot, or in
/// the held one with its block entity, and always tells the server what the
/// held slot contains. Only a creative player picks entities.
pub(in crate::game) fn pick_block(game: &mut Game, queue: &mut CommandQueue, kind: PickKind) {
    if game.dead() {
        return;
    }
    let creative = game.gamemode == GameMode::Creative;
    let copy_block_entity = creative && kind == PickKind::WithBlockEntity;
    let picked = match combat::pointed(game) {
        Pointed::Block(hit) => pointed_block(game, hit.block, copy_block_entity),
        Pointed::Entity(hit) if creative => {
            pointed_entity(game, hit.id).map(|picked| (picked, None))
        }
        Pointed::Entity(_) | Pointed::Miss => None,
    };
    let Some((picked, block_entity)) = picked else {
        return;
    };
    if let Some(tag) = block_entity {
        let held = window_slot(usize::from(game.hotbar.selected));
        let stack = stack_with_block_entity(picked, tag);
        game.windows.apply_set_slot(0, held, stack);
        game.hud_dirty = true;
    } else {
        let slots = game.windows.main_inventory();
        let pick = pick_in(&slots, game.hotbar.selected, picked, creative);
        for (index, stack) in pick.changed {
            game.windows.apply_set_slot(0, window_slot(index), stack);
        }
        if let Some(slot) = pick.select {
            select_slot(game, slot);
        }
    }
    if creative {
        let item = game.windows.selected_item().cloned();
        queue.push(ClientCommand::CreativeSlot {
            slot: window_slot(usize::from(game.hotbar.selected)),
            item: item.unwrap_or(ItemStack::EMPTY),
        });
    }
}

/// The item of the block at `pos`, with its block entity when asked for one.
fn pointed_block(
    game: &Game,
    pos: BlockPos,
    copy_block_entity: bool,
) -> Option<(PickedItem, Option<Nbt>)> {
    let world = game.world.as_ref()?;
    let store = game.server.block_entities();
    let at = (pos.x, pos.y, pos.z);
    // The server wrote these bytes: a malformed compound counts as none.
    let contents = store
        .block_entity(at)
        .and_then(|data| Nbt::parse(data.nbt.as_deref()?).ok());
    let picked = picked_item(world, pos, contents.as_ref())?;
    let block_entity = copy_block_entity
        .then(|| block_entity_nbt(world.block(pos), pos, contents.as_ref(), store.sign(at)))
        .flatten();
    Some((picked, block_entity))
}

/// The item of an entity; a part of a dragon has none, like the dragon.
fn pointed_entity(game: &Game, id: EntityId) -> Option<PickedItem> {
    picked_entity(game.entities.entities().get(&id)?)
}

/// The pick-block presses of the tick (MCP `Minecraft.runTick`, after the
/// attack and the use). While an item is in use the presses are read and
/// dropped.
pub(in crate::game) fn run_pick_blocks(game: &mut Game, queue: &mut CommandQueue) {
    let presses = std::mem::take(&mut game.hotbar.picks);
    if game.item_use.is_using() {
        return;
    }
    for kind in presses {
        pick_block(game, queue, kind);
    }
    // `setCurrentItem` changes the slot at once; the server hears of it at
    // the next sync.
    game.hotbar.applied = game.hotbar.selected;
}

/// The slot of the player window that holds a main inventory index
/// (the hotbar is the last row of the window).
fn window_slot(index: usize) -> i16 {
    let slot = if index < 9 { 36 + index } else { index };
    slot as i16
}

/// Selects a hotbar slot. Only the player's view changes; the server is told
/// by [`sync_held_item`] in a tick, once, whatever the number of presses.
pub(in crate::game) fn select_slot(game: &mut Game, slot: u8) {
    if slot < 9 && slot != game.hotbar.selected {
        game.hotbar.selected = slot;
        game.windows.set_selected_slot(slot);
        game.hud_dirty = true;
    }
}

/// The hotbar keys of the tick (MCP `Minecraft.runTick`: `for l in 0..9 { if
/// keyBindsHotbar[l].isPressed() { currentItem = l } }`). Each key gives up one
/// press per tick, in the order of the keys, so with several keys down the
/// highest wins whatever order they were pressed in; a key pressed twice
/// selects again at the next tick. The wheel, handled before, only counts
/// when no key was pressed.
pub(in crate::game) fn run_hotbar_keys(game: &mut Game) {
    if let Some(slot) = game.hotbar.take_key_press() {
        select_slot(game, slot);
    }
    game.hotbar.applied = game.hotbar.selected;
}

/// Tells the server the slot when it differs from the last one told (MCP
/// `PlayerControllerMP.syncCurrentPlayItem`, called by `updateController` at
/// the start of a tick).
pub(in crate::game) fn sync_held_item(game: &mut Game, queue: &mut CommandQueue) {
    if let Some(slot) = game.hotbar.take_sync() {
        queue.push(ClientCommand::HeldItemChange {
            slot: i16::from(slot),
        });
    }
}

/// The same sync, for the controller calls of a click: it goes ahead of the
/// first packet queued since `since` that is not the swing, which `clickMouse`
/// sends before it calls the controller. A click that queued only a swing did
/// not reach the controller and syncs nothing.
pub(in crate::game) fn sync_held_item_before_click(
    game: &mut Game,
    queue: &mut CommandQueue,
    since: usize,
) {
    if game.hotbar.applied == game.hotbar.synced {
        return;
    }
    let first =
        (since..queue.ordered.len()).find(|&at| !matches!(queue.ordered[at], ClientCommand::Swing));
    if let Some(at) = first {
        game.hotbar.synced = game.hotbar.applied;
        queue.ordered.insert(
            at,
            ClientCommand::HeldItemChange {
                slot: i16::from(game.hotbar.synced),
            },
        );
    }
}

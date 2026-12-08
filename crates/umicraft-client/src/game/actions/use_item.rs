// SPDX-License-Identifier: MIT OR Apache-2.0

//! The use button: placing, using the held item and opening doors.

use umicraft_game::collision::Aabb;
use umicraft_game::combat::body_size;
use umicraft_game::combat::{ClickViewer, Pointed};
use umicraft_game::editors::book::{WRITABLE_BOOK, WRITTEN_BOOK};
use umicraft_game::entity::dragon_parts::owner_of_part;
use umicraft_game::entity::{EntityId, EntityKind, EntityRecord};
use umicraft_game::gamemode::GameMode;
use umicraft_game::interaction::Outgoing;
use umicraft_game::item_use::{DoorToggle, UseOutput, UseTick};
use umicraft_game::placement::{Placement, Placer};

use super::swing_effects;
use crate::game::combat;
use crate::game::commands::{command_of, CommandQueue};
use crate::game::state::Game;
use crate::network::ClientCommand;

/// The arrow item id (MCP `Items.arrow`): a bow needs one to be drawn.
const ARROW: i16 = 262;

/// Runs one tick of the use button (`umicraft_game::item_use`): the clicks
/// on a block or in the air, the held button and the release.
///
/// MCP `Minecraft.runTick` right-clicks once per press
/// (`while (keyBindUseItem.isPressed()) rightClickMouse()`), all against the
/// `objectMouseOver` of the tick, unless an item was in use when the tick
/// began: then the presses are drained without a click. Each click is
/// applied before the next, which sees the block the first one placed.
pub(in crate::game) fn run_use(game: &mut Game, queue: &mut CommandQueue) {
    let presses = std::mem::take(&mut game.controls.use_presses);
    if game.dead() {
        return;
    }
    if presses > 0 || game.controls.input.use_item {
        gather_blocking_entities(game);
    }
    let pointed = combat::pointed(game);
    let Some(first) = use_click(
        game,
        &pointed,
        UseStep::Tick {
            pressed: presses > 0,
        },
    ) else {
        return;
    };
    let clicks_again = first.clicked;
    apply_use(game, queue, first);
    if !clicks_again {
        return;
    }
    for _ in 1..presses {
        if let Some(output) = use_click(game, &pointed, UseStep::PressAgain) {
            apply_use(game, queue, output);
        }
    }
}

/// Which part of the tick a call of [`use_click`] runs.
#[derive(Clone, Copy)]
enum UseStep {
    /// The tick itself: the first press (if any), the held button or the release.
    Tick { pressed: bool },
    /// One more press of the same tick.
    PressAgain,
}

/// Runs `step` of the use button against `pointed`; `None` without a world.
fn use_click(game: &mut Game, pointed: &Pointed, step: UseStep) -> Option<UseOutput> {
    // A part of a dragon is clicked through its dragon, under its own id.
    let entity = pointed.entity().and_then(|hit| {
        let entities = game.entities.entities();
        let record = entities
            .get(&hit.id)
            .or_else(|| owner_of_part(hit.id, entities))?;
        Some((record, hit))
    });
    let (Some(state), Some(world)) = (game.state.as_ref(), game.world.as_ref()) else {
        return None;
    };
    let item = game.windows.selected_item().cloned();
    let has_arrow = game
        .windows
        .main_inventory()
        .iter()
        .flatten()
        .any(|stack| stack.item_id == ARROW);
    let player = state.player();
    let tick = UseTick {
        mode: game.gamemode,
        pressed: matches!(step, UseStep::Tick { pressed: true }),
        held: game.controls.input.use_item,
        target: pointed.block(),
        entity,
        world,
        player: Some(Placer {
            position: player.position,
            bounds: player.bounding_box(),
            yaw: player.yaw,
            sneaking: player.sneaking,
            others: &game.blocking_entities,
        }),
        sneaking: player.sneaking,
        slot: game.hotbar.selected,
        item: item.as_ref(),
        food: game.vitals.food as i32,
        has_arrow,
        viewer: ClickViewer {
            id: EntityId(game.entity_id),
            uuid: game.body.uuid.map(u128::from_be_bytes),
        },
    };
    Some(match step {
        UseStep::Tick { .. } => game.item_use.tick(&mut game.interaction, &tick),
        UseStep::PressAgain => game.item_use.press_again(&mut game.interaction, &tick),
    })
}

/// Sends the packets of one use output and applies what it does locally.
fn apply_use(game: &mut Game, queue: &mut CommandQueue, output: UseOutput) {
    for outgoing in output.packets {
        if let Outgoing::UseItem { item } = &outgoing {
            // MCP `ItemWritableBook` / `ItemEditableBook.onItemRightClick`
            // open the book screen when the item is used.
            if matches!(item.item_id, WRITABLE_BOOK | WRITTEN_BOOK) {
                game.pending_book = Some(item.clone());
            }
        }
        queue.push(command_of(outgoing));
    }
    if let Some(door) = output.door {
        swing_door(game, door);
    }
    if let Some(placed) = output.placed {
        place_block(game, &placed);
    }
    if output.swing {
        // MCP `Minecraft.rightClickMouse`: a used item swings the arm.
        queue.push(ClientCommand::Swing);
        let effects = swing_effects(game);
        game.hand.swing(effects);
        game.body.animation.swing_item();
    }
}

/// Writes the block the client placed itself (MCP `ItemBlock.onItemUse` on
/// the client world) and takes the item from the stack outside creative
/// (`onPlayerRightClick` restores the size in creative). The server's
/// `Block Change` of the cell confirms or undoes it.
fn place_block(game: &mut Game, placed: &Placement) {
    if let Some(world) = game.world.as_mut() {
        for (position, state) in placed.changes() {
            tracing::debug!(?position, ?state, "placing a block");
            game.dirty.extend(world.apply_block_change(position, state));
        }
    }
    if game.gamemode != GameMode::Creative {
        game.windows.shrink_selected();
        game.hud_dirty = true;
    }
}

/// Gathers the boxes of the entities a placed block may not overlap
/// (`World.checkNoEntityCollision`: `preventEntitySpawning`, true for living
/// entities, boats, minecarts, primed TNT, falling blocks and ender
/// crystals).
fn gather_blocking_entities(game: &mut Game) {
    game.blocking_entities.clear();
    game.blocking_entities.extend(
        game.entities
            .entities()
            .values()
            .filter(|entity| keeps_blocks_out(entity.kind))
            .filter_map(body_box),
    );
}

fn keeps_blocks_out(kind: EntityKind) -> bool {
    kind.is_living()
        || matches!(
            kind,
            EntityKind::Boat
                | EntityKind::Minecart
                | EntityKind::PrimedTnt
                | EntityKind::FallingBlock
                | EntityKind::EnderCrystal
        )
}

/// The bounding box of an entity, from its feet and size.
fn body_box(entity: &EntityRecord) -> Option<Aabb> {
    let (width, height) = body_size(entity)?;
    let half = width / 2.0;
    let feet = entity.position;
    Some(Aabb::new(
        feet - glam::DVec3::new(half, 0.0, half),
        feet + glam::DVec3::new(half, height, half),
    ))
}

/// MCP `BlockDoor.onBlockActivated` runs on the client too: the door swings at
/// once and the player hears it. The server sends that sound to everyone but
/// the player who clicked (`playAuxSFXAtEntity`), so the clicking client has
/// to make it: it takes the same path as the `Effect` packet the others get.
fn swing_door(game: &mut Game, door: DoorToggle) {
    if let Some(world) = game.world.as_mut() {
        game.dirty
            .extend(world.apply_block_change(door.lower, door.state));
    }
    let Some(state) = game.state.as_mut() else {
        return;
    };
    // 1003 opens, 1006 closes (`RenderGlobal.playAuxSFX`).
    state.on_effect(&umicraft_protocol::packets::play::clientbound::Effect {
        effect_id: if door.opens() { 1003 } else { 1006 },
        x: door.clicked.x,
        y: door.clicked.y,
        z: door.clicked.z,
        data: 0,
        disable_relative_volume: false,
    });
}

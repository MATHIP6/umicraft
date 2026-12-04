// SPDX-License-Identifier: MIT OR Apache-2.0

//! The world facts the F3 screen prints (P9-h): entity and particle counts,
//! the chunk cache, biome, light, local difficulty and the block under the
//! crosshair.
//!
//! They live on the game thread (the world and the entities are there), so the
//! tick collects them into the frame and `debug_f3_view` only maps them to the
//! F3 input. Sources: MCP `GuiOverlayDebug.call` and
//! `getDebugInfoRight`; see `docs/sources.md`.

use umicraft_game::debug_f3::biomes::biome_name;
use umicraft_game::debug_f3::difficulty::local_difficulty;
use umicraft_game::debug_f3::{DebugLocation, LookedAtBlock, PropertyValue};
use umicraft_mesh::{actual_state_properties, BlockSource};
use umicraft_model::registry::definition;
use umicraft_world::{BlockPos, BlockState, World};

/// What the game thread knows for F3 and the render thread does not.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DebugWorld {
    /// All loaded entities (`World.getDebugLoadedEntities`).
    pub loaded_entities: usize,
    /// The live particles (`EffectRenderer.getStatistics`).
    pub particles: usize,
    /// The columns in the chunk cache (`MultiplayerChunkCache` sizes).
    pub chunk_cache: (usize, usize),
    /// The feet position of the player (`boundingBox.minY` is the feet y).
    pub feet: [f64; 3],
    /// Biome and light at the feet; `None` while the column is not loaded.
    pub location: Option<DebugLocation>,
    /// The block under the crosshair.
    pub looking_at: Option<LookedAtBlock>,
    /// Execution time of the previous 20 Hz simulation tick, in microseconds.
    pub tick_micros: u32,
    /// Cumulative CPU time spent handling network `PlayEvent`s during the tick window, in microseconds.
    pub net_event_micros: u32,
    /// Execution time spent executing input handlers on the game thread, in microseconds.
    pub input_processing_micros: u32,
    /// Time an input event spent waiting in the channel before being dequeued, in microseconds.
    pub input_queue_latency_micros: u32,
    /// Total count of server position setbacks/corrections (packet 0x08).
    pub resyncs: u32,
    /// Measured simulation TPS (target: 20.0).
    pub real_tps: f32,
    /// Delay of the latest tick from its scheduled instant, in microseconds.
    pub tick_delay_us: u32,
    /// Maximum tick delay observed, in microseconds.
    pub max_tick_delay_us: u32,
    /// Cumulative catch-up simulation ticks executed.
    pub catch_up_ticks: u64,
    /// Current number of unread events in the network inbox.
    pub net_queue_depth: usize,
    /// Current count of dirty chunk sections awaiting mesh snapshots.
    pub dirty_chunks: usize,
    /// Horizontal speed over the last tick, blocks per second (Better F3).
    pub speed: f64,
    /// The dimension id, `None` before a world (Better F3).
    pub dimension: Option<i8>,
    /// The brand the server announced (Better F3).
    pub server_brand: Option<String>,
}

/// The inputs of [`collect`] that are not in the world.
#[derive(Debug, Clone, Copy, Default)]
pub struct DebugInputs {
    /// Entities in the store.
    pub loaded_entities: usize,
    /// Live particles.
    pub particles: usize,
    /// The feet position of the player.
    pub feet: [f64; 3],
    /// The block the crosshair points at.
    pub target: Option<BlockPos>,
    /// The server difficulty, 0 peaceful to 3 hard.
    pub difficulty: u8,
    /// The time of day in ticks.
    pub world_time: i64,
    /// Execution time of the previous 20 Hz simulation tick, in microseconds.
    pub tick_micros: u32,
    /// Cumulative CPU time spent handling network `PlayEvent`s during the tick window, in microseconds.
    pub net_event_micros: u32,
    /// Execution time spent executing input handlers on the game thread, in microseconds.
    pub input_processing_micros: u32,
    /// Time an input event spent waiting in the channel before being dequeued, in microseconds.
    pub input_queue_latency_micros: u32,
    /// Total count of server position setbacks/corrections.
    pub resyncs: u32,
    /// Measured simulation TPS.
    pub real_tps: f32,
    /// Delay of the latest tick from its scheduled instant, in microseconds.
    pub tick_delay_us: u32,
    /// Maximum tick delay observed, in microseconds.
    pub max_tick_delay_us: u32,
    /// Cumulative catch-up simulation ticks executed.
    pub catch_up_ticks: u64,
    /// Current number of unread events in the network inbox.
    pub net_queue_depth: usize,
    /// Current count of dirty chunk sections awaiting mesh snapshots.
    pub dirty_chunks: usize,
}

/// Gathers the facts of one tick.
#[must_use]
pub fn collect(world: &World, inputs: &DebugInputs) -> DebugWorld {
    let feet = BlockPos::new(
        inputs.feet[0].floor() as i32,
        inputs.feet[1].floor() as i32,
        inputs.feet[2].floor() as i32,
    );
    let columns = world.chunk_count();
    DebugWorld {
        loaded_entities: inputs.loaded_entities,
        particles: inputs.particles,
        chunk_cache: (columns, columns),
        feet: inputs.feet,
        location: location(world, feet, inputs),
        looking_at: inputs
            .target
            .map(|pos| looked_at(world, pos, world.block(pos))),
        tick_micros: inputs.tick_micros,
        net_event_micros: inputs.net_event_micros,
        input_processing_micros: inputs.input_processing_micros,
        input_queue_latency_micros: inputs.input_queue_latency_micros,
        resyncs: inputs.resyncs,
        real_tps: inputs.real_tps,
        tick_delay_us: inputs.tick_delay_us,
        max_tick_delay_us: inputs.max_tick_delay_us,
        catch_up_ticks: inputs.catch_up_ticks,
        net_queue_depth: inputs.net_queue_depth,
        dirty_chunks: inputs.dirty_chunks,
        // Filled by the caller, which has the game.
        speed: 0.0,
        dimension: None,
        server_brand: None,
    }
}

/// Biome and light at `pos`, `None` while the column is not loaded.
fn location(world: &World, pos: BlockPos, inputs: &DebugInputs) -> Option<DebugLocation> {
    let biome = biome_name(world.biome(pos)?)?;
    let light = world.light(pos);
    Some(DebugLocation {
        biome,
        light: light.combined(),
        sky_light: light.sky,
        block_light: light.block,
        local_difficulty: local_difficulty(inputs.difficulty, inputs.world_time),
        day: (inputs.world_time.max(0) / 24_000) as u64,
    })
}

/// The registry name and properties of the looked-at block.
///
/// The properties come from the model registry's variant key
/// (`facing=north,half=upper`), which lists the actual-state properties in the
/// reference's alphabetical order. A key of `normal` has none, except that a
/// document named differently from the block (`granite` for `stone`) is the
/// `variant` property. The connections of fences, panes and walls come from
/// the neighbours in `world` (`umicraft_mesh::actual_state_properties`, the
/// mesher's own `getActualState`), so they also override the registry's
/// `false`.
fn looked_at(world: &dyn BlockSource, pos: BlockPos, state: BlockState) -> LookedAtBlock {
    let definition = definition(state.id());
    let name = definition.map_or("air", |definition| definition.name);
    let rule = definition.and_then(|definition| definition.state(state.metadata()));
    let mut properties = Vec::new();
    if let Some(rule) = rule {
        if rule.variant == "normal" {
            if rule.blockstate != name {
                properties.push((
                    "variant".to_owned(),
                    PropertyValue::Text(rule.blockstate.to_owned()),
                ));
            }
        } else {
            properties.extend(rule.variant.split(',').filter_map(property));
        }
    }
    let actual = actual_state_properties(world, [pos.x, pos.y, pos.z], state);
    merge_actual_state(&mut properties, actual);
    LookedAtBlock {
        pos: [pos.x, pos.y, pos.z],
        name: format!("minecraft:{name}"),
        properties,
    }
}

/// Applies the neighbour-dependent `actual` values over `properties`, adding
/// the ones the registry key lacks, and keeps the reference's alphabetical
/// order (`BlockState` sorts its properties by name).
fn merge_actual_state(
    properties: &mut Vec<(String, PropertyValue)>,
    actual: Vec<(&'static str, &'static str)>,
) {
    for (name, value) in actual {
        let value = property_value(value);
        match properties.iter_mut().find(|(key, _)| key == name) {
            Some(entry) => entry.1 = value,
            None => properties.push((name.to_owned(), value)),
        }
    }
    properties.sort_by(|a, b| a.0.cmp(&b.0));
}

/// A property value from its blockstate text.
fn property_value(value: &str) -> PropertyValue {
    match value {
        "true" => PropertyValue::Bool(true),
        "false" => PropertyValue::Bool(false),
        other => PropertyValue::Text(other.to_owned()),
    }
}

/// One `key=value` pair of a variant key.
fn property(pair: &str) -> Option<(String, PropertyValue)> {
    let (key, value) = pair.split_once('=')?;
    Some((key.to_owned(), property_value(value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(state: BlockState) -> LookedAtBlock {
        looked_at(&World::default(), BlockPos::new(1, 2, 3), state)
    }

    #[test]
    fn a_fence_next_to_stone_reads_as_connected() {
        let fence = BlockState::new(85, 0);
        let block = looked_at(&TwoBlocks(fence), BlockPos::new(0, 0, 0), fence);
        assert_eq!(block.name, "minecraft:fence");
        assert!(block
            .properties
            .contains(&("east".to_owned(), PropertyValue::Bool(true))));
        assert!(block
            .properties
            .contains(&("west".to_owned(), PropertyValue::Bool(false))));
    }

    /// A fence at the origin with stone to its east.
    struct TwoBlocks(BlockState);

    impl BlockSource for TwoBlocks {
        fn block(&self, x: i32, y: i32, z: i32) -> BlockState {
            match (x, y, z) {
                (0, 0, 0) => self.0,
                (1, 0, 0) => BlockState::new(1, 0),
                _ => BlockState::AIR,
            }
        }
    }

    #[test]
    fn a_lever_lists_its_properties_in_order() {
        let block = at(BlockState::new(69, 1));
        assert_eq!(block.name, "minecraft:lever");
        assert_eq!(block.pos, [1, 2, 3]);
        assert_eq!(
            block.properties,
            [
                ("facing".to_owned(), PropertyValue::Text("east".to_owned())),
                ("powered".to_owned(), PropertyValue::Bool(false)),
            ]
        );
    }

    #[test]
    fn granite_is_the_variant_of_stone() {
        let block = at(BlockState::new(1, 1));
        assert_eq!(block.name, "minecraft:stone");
        assert_eq!(
            block.properties,
            [(
                "variant".to_owned(),
                PropertyValue::Text("granite".to_owned())
            )]
        );
    }

    #[test]
    fn a_plain_block_has_no_properties() {
        assert!(at(BlockState::new(1, 0)).properties.is_empty());
    }

    #[test]
    fn air_is_named_and_empty() {
        let block = at(BlockState::AIR);
        assert_eq!(block.name, "minecraft:air");
        assert!(block.properties.is_empty());
    }
}

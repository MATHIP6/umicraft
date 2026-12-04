// SPDX-License-Identifier: MIT OR Apache-2.0

//! The vanilla F3 debug screen as text (P9-g, ADR-0036).
//!
//! [`DebugF3Lines::build`] turns a plain [`DebugF3Input`] into the two columns
//! of MCP 1.8.8 `GuiOverlayDebug` (`call` for the left one,
//! `getDebugInfoRight` for the right one), in the vanilla order and with the
//! vanilla `String.format` patterns. The module has no GPU and no clock: the
//! client gathers the numbers, the renderer draws the lines.
//!
//! Differences from the reference are deliberate and listed in
//! `docs/parity.md`: the `Java:` / `CPU:` / `Allocated:` lines and the GL
//! vendor/renderer/version lines are replaced by the memory line and the GPU
//! adapter and backend, and the `vbo` flag, the shader line and the
//! integrated-server difficulty lookup do not exist.
//!
//! Empty strings are real lines (vanilla draws no band for them but they take
//! a row), so the renderer must skip the band, not the row.
//!
//! ```
//! use umicraft_game::debug_f3::{DebugF3Input, DebugF3Lines};
//!
//! let lines = DebugF3Lines::build(&DebugF3Input::default());
//! assert_eq!(lines.left[0], "Minecraft 1.8.8 (Umicraft)");
//! ```

use std::fmt::Write as _;

pub mod biomes;
pub mod difficulty;
mod modules;

pub use modules::{Column, Layout, LineStyle, ModularLines, Module, Slot, DEFAULT_COLOR};

/// The first left line (`"Minecraft 1.8.8 (" + version + "/" + brand + ")"`).
pub const VERSION_LINE: &str = "Minecraft 1.8.8 (Umicraft)";

/// The section sign colour prefix of `EnumChatFormatting.GREEN`.
pub const GREEN: &str = "\u{a7}a";
/// The section sign colour prefix of `EnumChatFormatting.RED`.
pub const RED: &str = "\u{a7}c";

/// The four horizontal facings in `EnumFacing.HORIZONTALS` order (the
/// `horizonalIndex` of each constant: south 0, west 1, north 2, east 3).
const HORIZONTALS: [Facing; 4] = [Facing::South, Facing::West, Facing::North, Facing::East];

/// A horizontal direction (`EnumFacing` without up and down).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Facing {
    /// Negative Z.
    North,
    /// Positive Z.
    South,
    /// Negative X.
    West,
    /// Positive X.
    East,
}

impl Facing {
    /// The facing of a yaw in degrees (`Entity.getHorizontalFacing`).
    #[must_use]
    pub fn from_yaw(yaw: f32) -> Self {
        let index = (f64::from(yaw) * 4.0 / 360.0 + 0.5).floor() as i64 & 3;
        HORIZONTALS[index as usize]
    }

    /// The lower-case name `EnumFacing.toString` prints.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::North => "north",
            Self::South => "south",
            Self::West => "west",
            Self::East => "east",
        }
    }

    /// The text after the name in the `Facing:` line.
    #[must_use]
    pub const fn towards(self) -> &'static str {
        match self {
            Self::North => "Towards negative Z",
            Self::South => "Towards positive Z",
            Self::West => "Towards negative X",
            Self::East => "Towards positive X",
        }
    }
}

/// The light and biome of the block the player stands in
/// (`Chunk.getBiome`, `getLightSubtracted`, `getLightFor`).
#[derive(Debug, Clone, PartialEq)]
pub struct DebugLocation {
    /// The biome name (`BiomeGenBase.biomeName`).
    pub biome: String,
    /// The combined light (`getLightSubtracted(pos, 0)`).
    pub light: u8,
    /// The sky light (`getLightFor(SKY, pos)`).
    pub sky_light: u8,
    /// The block light (`getLightFor(BLOCK, pos)`).
    pub block_light: u8,
    /// `DifficultyInstance.getAdditionalDifficulty`.
    pub local_difficulty: f32,
    /// `world time / 24000`.
    pub day: u64,
}

/// A block state property value (`IBlockState.getProperties`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropertyValue {
    /// A boolean, drawn green when true and red when false.
    Bool(bool),
    /// Any other value, already converted to its name.
    Text(String),
}

/// The block under the crosshair (`objectMouseOver` of type BLOCK).
#[derive(Debug, Clone, PartialEq)]
pub struct LookedAtBlock {
    /// The block position.
    pub pos: [i32; 3],
    /// The registry name, for example `minecraft:stone`.
    pub name: String,
    /// The actual state's properties in the reference order.
    pub properties: Vec<(String, PropertyValue)>,
}

/// Frame-time facts the vanilla screen does not print (Better F3, ADR-0105),
/// as the client's rolling frame window computes them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FrameTimes {
    /// Mean frame time, milliseconds.
    pub mean_ms: f32,
    /// 99th percentile frame time, milliseconds.
    pub p99_ms: f32,
    /// 1% low frames per second.
    pub low_1: f32,
    /// 0.1% low frames per second.
    pub low_0_1: f32,
}

/// Everything the debug screen prints, as plain numbers and strings.
#[derive(Debug, Clone, PartialEq)]
pub struct DebugF3Input {
    /// Frames counted in the last second (`Minecraft.debugFPS`).
    pub fps: u32,
    /// Chunk meshes rebuilt in the last second (`RenderChunk.renderChunksUpdated`).
    pub chunk_updates: u32,
    /// The frame-rate limit, `None` for unlimited (printed `inf`).
    pub fps_limit: Option<u32>,
    /// Vertical sync is on.
    pub vsync: bool,
    /// Fancy graphics are on (off prints ` fast`).
    pub fancy_graphics: bool,
    /// Cloud setting: 0 off, 1 fast, 2 fancy.
    pub clouds: u8,
    /// Chunk meshes drawn (`C:` numerator).
    pub chunks_rendered: usize,
    /// Chunk meshes in the view frustum array (`C:` denominator).
    pub chunks_total: usize,
    /// The render distance in chunks (`D:`).
    pub render_distance: u32,
    /// Entities drawn (`E:` numerator).
    pub entities_rendered: usize,
    /// Entities considered (`E:` denominator).
    pub entities_total: usize,
    /// Entities culled by the frustum (`B:`).
    pub entities_hidden: usize,
    /// The live particle count (`EffectRenderer.getStatistics`).
    pub particles: usize,
    /// All loaded entities (`World.getDebugLoadedEntities`).
    pub loaded_entities: usize,
    /// Chunks in the client cache (`MultiplayerChunkCache` hash size, list size).
    pub chunk_cache: (usize, usize),
    /// The view entity's feet position (`posX`, `boundingBox.minY`, `posZ`).
    pub feet: [f64; 3],
    /// The view entity's yaw in degrees.
    pub yaw: f32,
    /// The view entity's pitch in degrees.
    pub pitch: f32,
    /// Biome and light, `None` while the chunk is not loaded.
    pub location: Option<DebugLocation>,
    /// The block under the crosshair, if any.
    pub looking_at: Option<LookedAtBlock>,
    /// The reduced debug info flag (`hasReducedDebug || reducedDebugInfo`).
    pub reduced: bool,
    /// Process memory in use, bytes.
    pub memory_used: u64,
    /// Process memory ceiling, bytes (0 prints 0 %).
    pub memory_max: u64,
    /// The window size in pixels.
    pub display: (u32, u32),
    /// The GPU name (wgpu adapter), in place of `GL_RENDERER`.
    pub gpu_name: String,
    /// The GPU vendor or driver, in place of `GL_VENDOR`.
    pub gpu_vendor: String,
    /// The graphics backend (Vulkan, Metal ...), in place of `GL_VERSION`.
    pub gpu_backend: String,
    /// Frame-time facts, `None` before a frame was measured. Better F3 only,
    /// like the four fields below.
    pub frames: Option<FrameTimes>,
    /// Horizontal speed, blocks per second.
    pub speed: f64,
    /// The dimension id (-1 nether, 0 overworld, 1 end).
    pub dimension: Option<i8>,
    /// The brand the server announced on `MC|Brand`.
    pub server_brand: Option<String>,
    /// Round-trip time to the server, milliseconds.
    pub ping_ms: Option<u32>,
}

impl Default for DebugF3Input {
    fn default() -> Self {
        Self {
            fps: 0,
            chunk_updates: 0,
            fps_limit: None,
            vsync: false,
            fancy_graphics: true,
            clouds: 2,
            chunks_rendered: 0,
            chunks_total: 0,
            render_distance: 0,
            entities_rendered: 0,
            entities_total: 0,
            entities_hidden: 0,
            particles: 0,
            loaded_entities: 0,
            chunk_cache: (0, 0),
            feet: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            location: None,
            looking_at: None,
            reduced: false,
            memory_used: 0,
            memory_max: 0,
            display: (0, 0),
            gpu_name: String::new(),
            gpu_vendor: String::new(),
            gpu_backend: String::new(),
            frames: None,
            speed: 0.0,
            dimension: None,
            server_brand: None,
            ping_ms: None,
        }
    }
}

/// The two columns of the debug screen, top to bottom.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DebugF3Lines {
    /// The left column, drawn from `(2, 2)`.
    pub left: Vec<String>,
    /// The right column, right aligned at `width - 2`. Property lines carry
    /// [`GREEN`] / [`RED`] prefixes.
    pub right: Vec<String>,
}

impl DebugF3Lines {
    /// Builds both columns in the vanilla order.
    #[must_use]
    pub fn build(input: &DebugF3Input) -> Self {
        // Sized for a full screen, so that building it never grows a column.
        let mut lines = Self {
            left: Vec::with_capacity(16),
            right: Vec::with_capacity(16),
        };
        modules::vanilla(input, &mut |_, column, line| match column {
            Column::Left => lines.left.push(line),
            Column::Right => lines.right.push(line),
        });
        lines
    }
}

/// `MathHelper.wrapAngleTo180_float`.
fn wrap_angle_180(value: f32) -> f32 {
    let mut wrapped = value % 360.0;
    if wrapped >= 180.0 {
        wrapped -= 360.0;
    }
    if wrapped < -180.0 {
        wrapped += 360.0;
    }
    wrapped
}

/// The `Minecraft.debug` line: `%d fps (%d chunk update%s) T: %s%s%s%s`.
fn fps_line(input: &DebugF3Input) -> String {
    let plural = if input.chunk_updates == 1 { "" } else { "s" };
    let limit = input
        .fps_limit
        .map_or_else(|| "inf".to_owned(), |limit| limit.to_string());
    let clouds = match input.clouds {
        0 => "",
        1 => " fast-clouds",
        _ => " fancy-clouds",
    };
    format!(
        "{} fps ({} chunk update{plural}) T: {limit}{}{}{clouds}",
        input.fps,
        input.chunk_updates,
        if input.vsync { " vsync" } else { "" },
        if input.fancy_graphics { "" } else { " fast" },
    )
}

/// The `C:` line.
fn render_chunks_line(input: &DebugF3Input) -> String {
    format!(
        "C: {}/{} D: {}",
        input.chunks_rendered, input.chunks_total, input.render_distance
    )
}

/// The `E:` and `P:` lines.
fn entity_lines(input: &DebugF3Input) -> [String; 2] {
    [
        format!(
            "E: {}/{}, B: {}, I: {}",
            input.entities_rendered,
            input.entities_total,
            input.entities_hidden,
            input
                .entities_total
                .saturating_sub(input.entities_hidden + input.entities_rendered),
        ),
        format!("P: {}. T: All: {}", input.particles, input.loaded_entities),
    ]
}

/// The `MultiplayerChunkCache:` line.
fn chunk_cache_line(input: &DebugF3Input) -> String {
    format!(
        "MultiplayerChunkCache: {}, {}",
        input.chunk_cache.0, input.chunk_cache.1
    )
}

/// The block position of the feet (`new BlockPos(posX, minY, posZ)`).
fn block_pos(feet: [f64; 3]) -> [i32; 3] {
    feet.map(|axis| axis.floor() as i32)
}

/// The position lines; reduced debug info only gives the chunk-relative one.
fn coordinate_lines(input: &DebugF3Input, push: &mut impl FnMut(String)) {
    let [x, y, z] = block_pos(input.feet);
    if input.reduced {
        push(format!("Chunk-relative: {} {} {}", x & 15, y & 15, z & 15));
        return;
    }
    push(format!(
        "XYZ: {:.3} / {:.5} / {:.3}",
        input.feet[0], input.feet[1], input.feet[2]
    ));
    push(format!("Block: {x} {y} {z}"));
    push(format!(
        "Chunk: {} {} {} in {} {} {}",
        x & 15,
        y & 15,
        z & 15,
        x >> 4,
        y >> 4,
        z >> 4
    ));
}

/// The `Facing:` line.
fn facing_line(input: &DebugF3Input) -> String {
    let facing = Facing::from_yaw(input.yaw);
    format!(
        "Facing: {} ({}) ({:.1} / {:.1})",
        facing.name(),
        facing.towards(),
        wrap_angle_180(input.yaw),
        wrap_angle_180(input.pitch)
    )
}

/// Biome, light and local difficulty, once the chunk is loaded.
fn world_lines(input: &DebugF3Input, push: &mut impl FnMut(String)) {
    if let Some(place) = &input.location {
        push(format!("Biome: {}", place.biome));
        push(format!(
            "Light: {} ({} sky, {} block)",
            place.light, place.sky_light, place.block_light
        ));
        push(format!(
            "Local Difficulty: {:.2} (Day {})",
            place.local_difficulty, place.day
        ));
    }
}

/// The `Looking at:` line.
fn looking_at_line(block: &LookedAtBlock) -> String {
    let [x, y, z] = block.pos;
    format!("Looking at: {x} {y} {z}")
}

/// `Mem: % 2d%% %03d/%03dMB`; the space flag prints a leading space.
fn memory_line(used: u64, max: u64) -> String {
    let megabytes = |bytes: u64| bytes / 1024 / 1024;
    // Where the memory of the machine is not read, only the process is shown.
    if max == 0 {
        return format!("Mem: {}MB", megabytes(used));
    }
    let percent = (used * 100).checked_div(max).unwrap_or(0);
    format!(
        "Mem:  {percent}% {:03}/{:03}MB",
        megabytes(used),
        megabytes(max)
    )
}

/// The name and property lines of the looked-at block (`name: value`, booleans
/// coloured).
fn block_lines(block: &LookedAtBlock, push: &mut impl FnMut(String)) {
    push(block.name.clone());
    for (name, value) in &block.properties {
        let mut line = format!("{name}: ");
        match value {
            PropertyValue::Bool(true) => write!(line, "{GREEN}true"),
            PropertyValue::Bool(false) => write!(line, "{RED}false"),
            PropertyValue::Text(text) => write!(line, "{text}"),
        }
        .ok();
        push(line);
    }
}

/// The `Display:`, GPU name and backend lines.
fn display_lines(input: &DebugF3Input, push: &mut impl FnMut(String)) {
    push(format!(
        "Display: {}x{} ({})",
        input.display.0, input.display.1, input.gpu_vendor
    ));
    push(input.gpu_name.clone());
    push(input.gpu_backend.clone());
}

#[cfg(test)]
mod tests;

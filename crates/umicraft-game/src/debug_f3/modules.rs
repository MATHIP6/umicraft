// SPDX-License-Identifier: MIT OR Apache-2.0

//! The debug screen cut into modules (Better F3, ADR-0105): the player picks
//! which ones show, in which order and column, and their colours. The vanilla
//! screen is [`vanilla`] with every vanilla group; both use the same formatting.

use super::{
    block_lines, chunk_cache_line, coordinate_lines, display_lines, entity_lines, facing_line,
    fps_line, looking_at_line, memory_line, render_chunks_line, world_lines, DebugF3Input,
    DebugF3Lines, VERSION_LINE,
};

/// The vanilla text colour `14737632`, the default of every module.
pub const DEFAULT_COLOR: u32 = 0xE0_E0E0;

/// One group of lines of the debug screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Module {
    /// Client name and version.
    Version,
    /// FPS, frame cap, `VSync`, chunk updates.
    Fps,
    /// 1% and 0.1% low FPS.
    FpsLows,
    /// Mean and p99 frame time.
    FrameTime,
    /// XYZ, block, chunk and chunk-relative position.
    Coordinates,
    /// Direction, yaw and pitch.
    Facing,
    /// Horizontal speed.
    Speed,
    /// Biome, light, local difficulty, dimension.
    World,
    /// Sky and block light on their own lines.
    LightDetail,
    /// Entities and particles.
    Entities,
    /// Rendered chunks, render distance, chunk cache.
    Chunks,
    /// The block under the crosshair.
    TargetedBlock,
    /// Memory, window size, GPU.
    System,
    /// Server brand and ping.
    Server,
}

impl Module {
    /// Every module.
    pub const ALL: [Self; 14] = [
        Self::Version,
        Self::Fps,
        Self::FpsLows,
        Self::FrameTime,
        Self::Coordinates,
        Self::Facing,
        Self::Speed,
        Self::World,
        Self::LightDetail,
        Self::Entities,
        Self::Chunks,
        Self::TargetedBlock,
        Self::System,
        Self::Server,
    ];

    /// The identifier saved in `options.toml`.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Version => "version",
            Self::Fps => "fps",
            Self::FpsLows => "fps_lows",
            Self::FrameTime => "frame_time",
            Self::Coordinates => "coordinates",
            Self::Facing => "facing",
            Self::Speed => "speed",
            Self::World => "world",
            Self::LightDetail => "light_detail",
            Self::Entities => "entities",
            Self::Chunks => "chunks",
            Self::TargetedBlock => "targeted_block",
            Self::System => "system",
            Self::Server => "server",
        }
    }

    /// The module saved as `id`.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|module| module.id() == id)
    }

    /// Whether the vanilla screen has no such line.
    const fn is_extra(self) -> bool {
        matches!(
            self,
            Self::FpsLows | Self::FrameTime | Self::Speed | Self::LightDetail | Self::Server
        )
    }
}

/// A column of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    /// From the left edge.
    Left,
    /// Against the right edge.
    Right,
}

/// What the player chose for one module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    /// Which module.
    pub module: Module,
    /// Whether it is drawn.
    pub shown: bool,
    /// Where.
    pub column: Column,
    /// Colour of the labels, `0xRRGGBB`.
    pub label: u32,
    /// Colour of the values, `0xRRGGBB`.
    pub value: u32,
}

/// The player's screen. It is `Copy`: reading it each frame never allocates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// The modules in the player's order.
    pub slots: [Slot; Module::ALL.len()],
    /// Keep the vanilla rows and columns for the vanilla modules.
    pub vanilla_order: bool,
}

/// How one line is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineStyle {
    /// Bytes of the line, from its start, that are its label.
    pub label_len: usize,
    /// Colour of the label, `0xRRGGBB`.
    pub label: u32,
    /// Colour of the rest, `0xRRGGBB`.
    pub value: u32,
}

/// The two columns of Better F3 with the style of each line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModularLines {
    /// The text.
    pub lines: DebugF3Lines,
    /// The styles of `lines.left`, one per line.
    pub left_styles: Vec<LineStyle>,
    /// The styles of `lines.right`, one per line.
    pub right_styles: Vec<LineStyle>,
}

impl ModularLines {
    /// Builds the screen the player laid out.
    #[must_use]
    pub fn build(input: &DebugF3Input, layout: &Layout) -> Self {
        let mut out = Self {
            lines: DebugF3Lines {
                left: Vec::with_capacity(32),
                right: Vec::with_capacity(32),
            },
            left_styles: Vec::with_capacity(32),
            right_styles: Vec::with_capacity(32),
        };
        if layout.vanilla_order {
            let find = |module| layout.slots.iter().find(|slot| slot.module == module);
            vanilla(input, &mut |module, column, line| match module {
                // A separator, unless everything above it is hidden.
                None => out.separate(column),
                Some(module) => {
                    if let Some(slot) = find(module).filter(|slot| slot.shown) {
                        out.push(slot, column, line);
                    }
                }
            });
            // The dimension and the modules vanilla lacks follow.
            for slot in layout.slots.iter().filter(|slot| slot.shown) {
                if slot.module == Module::World && !input.reduced {
                    dimension(input, &mut |line| out.push(slot, slot.column, line));
                } else if slot.module.is_extra() {
                    module_lines(slot.module, input, &mut |line| {
                        out.push(slot, slot.column, line);
                    });
                }
            }
        } else {
            for slot in layout.slots.iter().filter(|slot| slot.shown) {
                module_lines(slot.module, input, &mut |line| {
                    out.push(slot, slot.column, line);
                });
            }
        }
        out
    }

    fn column(&mut self, column: Column) -> (&mut Vec<String>, &mut Vec<LineStyle>) {
        match column {
            Column::Left => (&mut self.lines.left, &mut self.left_styles),
            Column::Right => (&mut self.lines.right, &mut self.right_styles),
        }
    }

    fn push(&mut self, slot: &Slot, column: Column, line: String) {
        // The FPS, version and GPU lines have no label; `minecraft:stone` has
        // a colon but no `": "`.
        let label_len = match slot.module {
            Module::Version | Module::Fps => 0,
            _ => line.find(": ").map_or(0, |at| at + 1),
        };
        let style = LineStyle {
            label_len,
            label: slot.label,
            value: slot.value,
        };
        let (lines, styles) = self.column(column);
        lines.push(line);
        styles.push(style);
    }

    fn separate(&mut self, column: Column) {
        let (lines, styles) = self.column(column);
        if !lines.is_empty() {
            lines.push(String::new());
            styles.push(LineStyle {
                label_len: 0,
                label: DEFAULT_COLOR,
                value: DEFAULT_COLOR,
            });
        }
    }
}

/// The dimension line of the World module.
fn dimension(input: &DebugF3Input, push: &mut impl FnMut(String)) {
    let name = match input.dimension {
        Some(-1) => "Nether",
        Some(0) => "Overworld",
        Some(1) => "The End",
        _ => return,
    };
    push(format!("Dimension: {name}"));
}

/// The lines of one module. Reduced debug info hides everything that gives the
/// position away, the new modules included.
fn module_lines(module: Module, input: &DebugF3Input, push: &mut impl FnMut(String)) {
    match module {
        Module::Version => push(VERSION_LINE.to_owned()),
        Module::Fps => push(fps_line(input)),
        Module::FpsLows => {
            if let Some(frames) = input.frames {
                push(format!("1% low: {:.0} fps", frames.low_1));
                push(format!("0.1% low: {:.0} fps", frames.low_0_1));
            }
        }
        Module::FrameTime => {
            if let Some(frames) = input.frames {
                push(format!(
                    "Frame time: {:.2} ms avg, {:.2} ms p99",
                    frames.mean_ms, frames.p99_ms
                ));
            }
        }
        Module::Coordinates => coordinate_lines(input, push),
        Module::Facing if !input.reduced => push(facing_line(input)),
        Module::Speed if !input.reduced => {
            push(format!("Speed: {:.2} blocks/s", input.speed));
        }
        Module::World if !input.reduced => {
            world_lines(input, push);
            dimension(input, push);
        }
        Module::LightDetail if !input.reduced => {
            if let Some(place) = &input.location {
                push(format!("Sky light: {}", place.sky_light));
                push(format!("Block light: {}", place.block_light));
            }
        }
        Module::Facing | Module::Speed | Module::World | Module::LightDetail => {}
        Module::Entities => entity_lines(input).into_iter().for_each(push),
        Module::Chunks => {
            push(render_chunks_line(input));
            push(chunk_cache_line(input));
        }
        Module::TargetedBlock => {
            if let Some(block) = input.looking_at.as_ref().filter(|_| !input.reduced) {
                push(looking_at_line(block));
                block_lines(block, push);
            }
        }
        Module::System => {
            push(memory_line(input.memory_used, input.memory_max));
            display_lines(input, push);
        }
        Module::Server => {
            if let Some(brand) = &input.server_brand {
                push(format!("Server: {brand}"));
            }
            if let Some(ping) = input.ping_ms {
                push(format!("Ping: {ping} ms"));
            }
        }
    }
}

/// The vanilla screen in its order (`GuiOverlayDebug.call`, then
/// `getDebugInfoRight` with the GPU lines in place of GL). Each line comes with
/// its module, `None` for a blank separator.
pub(super) fn vanilla(input: &DebugF3Input, sink: &mut impl FnMut(Option<Module>, Column, String)) {
    use Column::{Left, Right};
    let mut left = |module: Module, line: String| sink(Some(module), Left, line);
    left(Module::Version, VERSION_LINE.to_owned());
    left(Module::Fps, fps_line(input));
    left(Module::Chunks, render_chunks_line(input));
    for line in entity_lines(input) {
        left(Module::Entities, line);
    }
    left(Module::Chunks, chunk_cache_line(input));
    sink(None, Left, String::new());
    coordinate_lines(input, &mut |line| {
        sink(Some(Module::Coordinates), Left, line)
    });
    if !input.reduced {
        sink(Some(Module::Facing), Left, facing_line(input));
        world_lines(input, &mut |line| sink(Some(Module::World), Left, line));
        if let Some(block) = &input.looking_at {
            sink(Some(Module::TargetedBlock), Left, looking_at_line(block));
        }
    }
    sink(
        Some(Module::System),
        Right,
        memory_line(input.memory_used, input.memory_max),
    );
    sink(None, Right, String::new());
    display_lines(input, &mut |line| sink(Some(Module::System), Right, line));
    if let Some(block) = input.looking_at.as_ref().filter(|_| !input.reduced) {
        sink(None, Right, String::new());
        block_lines(block, &mut |line| {
            sink(Some(Module::TargetedBlock), Right, line);
        });
    }
}

#[cfg(test)]
mod tests;

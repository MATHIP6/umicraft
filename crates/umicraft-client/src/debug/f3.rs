// SPDX-License-Identifier: MIT OR Apache-2.0

//! Assembles the vanilla F3 screen (P9-g) from what the window knows.
//!
//! The text rules live in `umicraft_game::debug_f3`; this module only maps
//! client state to its input. The world facts (biome, light, the block under
//! the crosshair, counts, the feet position) come from the game thread in
//! [`DebugWorld`]; the GPU names from [`AdapterSummary`].

use umicraft_game::debug_f3::{DebugF3Input, DebugF3Lines, FrameTimes, ModularLines};
use umicraft_render::{
    AdapterSummary, Camera, DebugF3Style, DebugF3View, DrawCallStats, FramePacingStats, GpuTimings,
    Renderer, SurfaceInfo, VramStats, GROUP_NAMES,
};

use crate::debug::better_f3::BetterF3;
use crate::debug::cpu_split::CpuReading;
use crate::debug::metrics::{FrameDistribution, InputLatencyMetrics};
use crate::debug::process_memory::MemoryUse;
use crate::debug::world::DebugWorld;
use crate::meshing::pool::MeshPoolStats;

use crate::options::{VideoOptions, UNLIMITED_FPS};
use crate::world_view::{SnapshotPacingStats, WorldView};

/// What the renderer knows about the GPU time of a frame (F2-0b).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GpuReading {
    /// The adapter has no timestamp queries.
    Unsupported,
    /// Supported, but no frame has come back yet.
    Pending,
    /// The newest finished frame.
    Ready(GpuTimings),
}

impl GpuReading {
    /// Reads the renderer, or `Unsupported` before it exists.
    #[must_use]
    pub fn of(renderer: Option<&Renderer>) -> Self {
        match renderer {
            Some(renderer) if renderer.gpu_timing_supported() => {
                renderer.gpu_timings().map_or(Self::Pending, Self::Ready)
            }
            _ => Self::Unsupported,
        }
    }

    /// The F3 line, e.g. `GPU 3.1 ms: sky 0.1, opaque 1.8, ...`.
    #[must_use]
    pub fn line(self) -> String {
        match self {
            Self::Unsupported => "GPU time: n/a".to_owned(),
            Self::Pending => "GPU time: ...".to_owned(),
            Self::Ready(timings) => {
                let groups: Vec<String> = GROUP_NAMES
                    .iter()
                    .zip(timings.ms)
                    .map(|(name, ms)| format!("{name} {ms:.2}"))
                    .collect();
                format!("GPU {:.2} ms: {}", timings.total_ms(), groups.join(", "))
            }
        }
    }
}

/// The numbers the window hands over each frame.
#[derive(Debug, Clone, Copy)]
pub struct F3Frame<'a> {
    /// The smoothed frames per second.
    pub fps: f32,
    /// Chunk meshes resident on the GPU.
    pub chunk_meshes: usize,
    /// The video options (render distance, graphics, frame cap).
    pub video: &'a VideoOptions,
    /// The window size in pixels.
    pub display: (u32, u32),
    /// The renderer camera.
    pub camera: &'a Camera,
    /// The world facts of the newest game frame.
    pub world: &'a DebugWorld,
    /// Entities and particles drawn in that frame.
    pub drawn: (usize, usize),
    /// Entities the mesher left out of view (`B:`).
    pub hidden: usize,
    /// The GPU adapter.
    pub adapter: &'a AdapterSummary,
    /// The process memory.
    pub memory: MemoryUse,
    /// The GPU time per group of draws.
    pub gpu: GpuReading,
    /// The CPU time per stage of the frame.
    pub cpu: Option<CpuReading>,
    /// Rolling frametime percentiles and 1%/0.1% low FPS.
    pub frame_dist: Option<FrameDistribution>,
    /// Draw call breakdown for the last rendered frame.
    pub draw_calls: DrawCallStats,
    /// Estimated GPU VRAM residency.
    pub vram: VramStats,
    /// Mean heap allocations per frame over the rolling window.
    pub mean_allocs_per_frame: f64,
    /// Mean heap bytes allocated per frame over the rolling window.
    pub mean_alloc_bytes_per_frame: f64,
    /// Mesh worker pool utilization and build latency.
    pub mesh_pool: MeshPoolStats,
    /// Whether runtime profiling (`--profile` / `F3+P`) is currently enabled.
    pub profiling_enabled: bool,
    /// Detailed latency metrics for the input subsystem.
    pub input_latency: InputLatencyMetrics,
    /// Surface and swapchain configuration.
    pub surface_info: Option<&'a SurfaceInfo>,
    /// Frame pacing and presentation interval metrics.
    pub frame_pacing: FramePacingStats,
    /// Snapshot publication pacing metrics.
    pub snapshot_pacing: SnapshotPacingStats,
    /// The profiler lines of the external mods; empty without any.
    pub mod_lines: &'a [String],
    /// The Better F3 screen, `None` for the vanilla one.
    pub better: Option<&'a BetterF3>,
    /// How far Better F3 has slid in.
    pub slide: f32,
    /// The round trip to the server, when measured.
    pub ping_ms: Option<u32>,
}

/// What only the window knows when F3 is drawn.
#[derive(Debug, Clone, Copy)]
pub struct Live<'a> {
    /// The smoothed frames per second.
    pub fps: f32,
    /// The CPU time per stage of the frame.
    pub cpu: Option<CpuReading>,
    /// Rolling frametime distribution.
    pub frame_dist: Option<FrameDistribution>,
    /// Mean heap allocations per frame.
    pub mean_allocs_per_frame: f64,
    /// Mean heap bytes allocated per frame.
    pub mean_alloc_bytes_per_frame: f64,
    /// The video options (render distance, graphics, frame cap).
    pub video: &'a VideoOptions,
    /// The window size in pixels.
    pub display: (u32, u32),
    /// The renderer camera.
    pub camera: &'a Camera,
    /// Detailed latency metrics for the input subsystem.
    pub input_latency: InputLatencyMetrics,
    /// The profiler lines of the external mods; empty without any.
    pub mod_lines: &'a [String],
    /// Entities the mesher leaves out of view this frame (`B:` of F3).
    pub hidden_entities: usize,
    /// The Better F3 screen, `None` for the vanilla one.
    pub better: Option<&'a BetterF3>,
    /// How far Better F3 has slid in.
    pub slide: f32,
}

/// Builds the F3 columns from the live renderer and world, falling back to
/// empty values before either exists.
#[must_use]
pub fn build_live(
    renderer: Option<&Renderer>,
    world: Option<&WorldView>,
    live: &Live<'_>,
) -> DebugF3View {
    let no_world = DebugWorld::default();
    let no_adapter = AdapterSummary::default();
    let surface_info = renderer.and_then(Renderer::surface_info);
    build(&F3Frame {
        fps: live.fps,
        chunk_meshes: renderer.map_or(0, Renderer::mesh_count),
        video: live.video,
        display: live.display,
        camera: live.camera,
        world: world.map_or(&no_world, WorldView::debug_world),
        drawn: world.map_or((0, 0), WorldView::drawn_counts),
        hidden: live.hidden_entities,
        adapter: renderer.map_or(&no_adapter, Renderer::adapter),
        memory: crate::debug::process_memory::read(),
        gpu: GpuReading::of(renderer),
        cpu: live.cpu,
        frame_dist: live.frame_dist,
        draw_calls: renderer.map_or_else(DrawCallStats::default, Renderer::draw_calls),
        vram: renderer.map_or_else(VramStats::default, Renderer::vram_stats),
        mean_allocs_per_frame: live.mean_allocs_per_frame,
        mean_alloc_bytes_per_frame: live.mean_alloc_bytes_per_frame,
        mesh_pool: world.map_or_else(MeshPoolStats::default, WorldView::mesh_pool_stats),
        profiling_enabled: umicraft_core::profiling::is_enabled(),
        input_latency: live.input_latency,
        surface_info: surface_info.as_ref(),
        frame_pacing: renderer.map_or_else(FramePacingStats::default, Renderer::frame_pacing_stats),
        snapshot_pacing: world.map_or_else(
            SnapshotPacingStats::default,
            WorldView::snapshot_pacing_stats,
        ),
        mod_lines: live.mod_lines,
        better: live.better,
        slide: live.slide,
        ping_ms: world.and_then(|world| world.hud().ping_ms),
    })
}

/// Maps the renderer camera to the Minecraft yaw and pitch in degrees.
///
/// The camera is turned half a turn and has its pitch flipped relative to the
/// game (`game::camera_angles`); this is the inverse.
fn game_angles(camera: &Camera) -> (f32, f32) {
    (
        (camera.yaw - std::f32::consts::PI).to_degrees(),
        (0.0 - camera.pitch).to_degrees(),
    )
}

/// Builds the two columns for the render thread.
#[must_use]
pub fn build(frame: &F3Frame<'_>) -> DebugF3View {
    let (yaw, pitch) = game_angles(frame.camera);
    let input = DebugF3Input {
        fps: frame.fps.round() as u32,
        fps_limit: (frame.video.max_fps < UNLIMITED_FPS).then_some(frame.video.max_fps),
        fancy_graphics: frame.video.fancy_graphics,
        clouds: frame.video.clouds,
        chunks_rendered: frame.chunk_meshes,
        chunks_total: frame.chunk_meshes,
        render_distance: u32::from(frame.video.render_distance),
        entities_rendered: frame.drawn.0.saturating_sub(frame.hidden),
        entities_total: frame.world.loaded_entities,
        entities_hidden: frame.hidden,
        particles: frame.drawn.1,
        loaded_entities: frame.world.loaded_entities,
        chunk_cache: frame.world.chunk_cache,
        feet: frame.world.feet,
        location: frame.world.location.clone(),
        looking_at: frame.world.looking_at.clone(),
        memory_used: frame.memory.used,
        memory_max: frame.memory.max,
        yaw,
        pitch,
        display: frame.display,
        gpu_name: frame.adapter.name.clone(),
        gpu_vendor: frame.adapter.vendor.clone(),
        gpu_backend: frame.adapter.backend.clone(),
        frames: frame.frame_dist.map(|dist| FrameTimes {
            mean_ms: dist.mean_ms,
            p99_ms: dist.p99_ms,
            low_1: dist.fps_1_low,
            low_0_1: dist.fps_0_1_low,
        }),
        speed: frame.world.speed,
        dimension: frame.world.dimension,
        // Cloned only for the screen that prints it.
        server_brand: frame.better.and(frame.world.server_brand.clone()),
        ping_ms: frame.ping_ms,
        ..DebugF3Input::default()
    };
    // Better F3 draws the modules the player kept and nothing else.
    if let Some(better) = frame.better {
        let out = ModularLines::build(&input, &better.layout);
        return DebugF3View {
            left: out.lines.left,
            right: out.lines.right,
            style: Some(DebugF3Style {
                left: out.left_styles,
                right: out.right_styles,
                shadow: better.shadow,
                band: better.band,
                scale: better.scale,
                slide: frame.slide,
            }),
        };
    }
    let lines = DebugF3Lines::build(&input);
    let mut right = lines.right;
    right.push(frame.gpu.line());
    right.push(CpuReading::line(frame.cpu));
    right.extend_from_slice(frame.mod_lines);
    if let Some(dist) = frame.frame_dist {
        right.push(dist.f3_line());
    }
    let dc = frame.draw_calls;
    let vram_mb = frame.vram.total_bytes() as f64 / (1024.0 * 1024.0);
    right.push(format!(
        "Draws: {} (sky {}, opq {}, ent {}, trn {}, ui {}) | VRAM: {:.1} MB",
        dc.total(),
        dc.sky,
        dc.opaque,
        dc.entities,
        dc.translucent,
        dc.ui,
        vram_mb,
    ));
    let game_pct = (f64::from(frame.world.tick_micros) / 50_000.0) * 100.0;
    let alloc_kib = frame.mean_alloc_bytes_per_frame / 1024.0;
    let prof_state = if frame.profiling_enabled { "ON" } else { "OFF" };
    let tps_val = if frame.world.real_tps > 0.0 {
        frame.world.real_tps
    } else {
        20.0
    };
    right.push(format!(
        "TPS: {:.1} | Game: {:.1}% ({} us, delay {} us, catchup {}) | Net: {} us (queue {}) | Mesh: {}/{}",
        tps_val,
        game_pct,
        frame.world.tick_micros,
        frame.world.tick_delay_us,
        frame.world.catch_up_ticks,
        frame.world.net_event_micros,
        frame.world.net_queue_depth,
        frame.mesh_pool.active_workers,
        frame.mesh_pool.worker_count,
    ));
    right.push(format!(
        "Allocs/f: {:.0} ({:.1} KiB) | Prof: {} | Dirty Chunks: {}",
        frame.mean_allocs_per_frame, alloc_kib, prof_state, frame.world.dirty_chunks,
    ));
    right.push(frame.input_latency.f3_line());
    if let Some(surf) = &frame.surface_info {
        right.push(format!(
            "Swapchain: {:?} | {:?} | {:?} | Latency: {} | Size: {}x{}",
            surf.backend.unwrap_or(wgpu::Backend::Vulkan),
            surf.format,
            surf.present_mode,
            surf.desired_maximum_frame_latency,
            surf.width,
            surf.height,
        ));
    }
    right.push(frame.frame_pacing.summary_line());
    right.push(frame.snapshot_pacing.f3_line());
    let [fx, fy, fz] = frame.world.feet;
    right.push(format!(
        "Move: feet [{:.2}, {:.2}, {:.2}] | Resyncs: {}",
        fx, fy, fz, frame.world.resyncs,
    ));
    DebugF3View {
        left: lines.left,
        right,
        style: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame<'a>(
        camera: &'a Camera,
        video: &'a VideoOptions,
        world: &'a DebugWorld,
        adapter: &'a AdapterSummary,
    ) -> F3Frame<'a> {
        F3Frame {
            fps: 59.6,
            chunk_meshes: 3,
            video,
            display: (854, 480),
            camera,
            world,
            drawn: (4, 17),
            hidden: 0,
            adapter,
            memory: MemoryUse {
                used: 300 * 1024 * 1024,
                max: 1024 * 1024 * 1024,
            },
            gpu: GpuReading::Unsupported,
            cpu: None,
            frame_dist: None,
            draw_calls: DrawCallStats::default(),
            vram: VramStats::default(),
            mean_allocs_per_frame: 0.0,
            mean_alloc_bytes_per_frame: 0.0,
            mesh_pool: MeshPoolStats::default(),
            profiling_enabled: false,
            input_latency: InputLatencyMetrics::default(),
            surface_info: None,
            frame_pacing: FramePacingStats::default(),
            snapshot_pacing: SnapshotPacingStats::default(),
            mod_lines: &[],
            better: None,
            slide: 1.0,
            ping_ms: None,
        }
    }

    #[test]
    fn better_f3_shows_the_lows_of_the_frame_window_and_off_stays_vanilla() {
        use crate::debug::metrics::FrameMetricsWindow;
        use std::time::{Duration, Instant};
        use umicraft_core::profiling::AllocDelta;

        // 999 frames of 2 ms, one of 5 ms and a last one of 20 ms, which
        // refreshes the window: it holds the newest 1000 frames.
        let mut window = FrameMetricsWindow::new();
        let start = Instant::now();
        for _ in 0..999 {
            window.push(start, 2.0, AllocDelta::default());
        }
        window.push(start, 5.0, AllocDelta::default());
        window.push(start + Duration::from_secs(1), 20.0, AllocDelta::default());
        let dist = window.distribution().expect("measured");

        let camera = Camera::default();
        let video = VideoOptions::default();
        let world = DebugWorld::default();
        let adapter = AdapterSummary::default();
        let mut frame = frame(&camera, &video, &world, &adapter);
        frame.frame_dist = Some(dist);
        let vanilla = build(&frame);
        assert_eq!(vanilla.style, None);
        assert!(!vanilla.left.iter().any(|line| line.contains("low")));

        let mods = crate::mods::runtime::ModsRuntime::new(&Default::default());
        assert_eq!(mods.better_f3(), None, "off by default");
        let view = mods.registry().mods();
        let better = view
            .filter(|view| view.meta.id.as_str() == "better_f3")
            .map(|view| BetterF3::read(view.settings))
            .next()
            .expect("the mod exists");
        frame.better = Some(&better);
        let shown = build(&frame);
        // The slowest 1 % are 20 ms, 5 ms and eight frames of 2 ms: 4.1 ms.
        assert!(
            shown.left.contains(&"1% low: 244 fps".to_owned()),
            "{:?}",
            shown.left
        );
        assert!(shown.left.contains(&"0.1% low: 50 fps".to_owned()));
        assert!(!shown.right.iter().any(|line| line.starts_with("Draws:")));
    }

    #[test]
    fn the_gpu_line_shows_n_a_pending_or_the_groups() {
        assert_eq!(GpuReading::Unsupported.line(), "GPU time: n/a");
        assert_eq!(GpuReading::Pending.line(), "GPU time: ...");
        let timings = GpuTimings {
            ms: [0.1, 1.5, 0.25, 0.5, 0.05],
        };
        assert_eq!(
            GpuReading::Ready(timings).line(),
            "GPU 2.40 ms: sky 0.10, opaque 1.50, entities 0.25, translucent 0.50, ui 0.05"
        );
    }

    #[test]
    fn the_camera_maps_to_the_game_angles() {
        let mut camera = Camera::default();
        camera.yaw = std::f32::consts::PI;
        camera.pitch = 0.0;
        let view = build(&frame(
            &camera,
            &VideoOptions::default(),
            &DebugWorld::default(),
            &AdapterSummary::default(),
        ));
        assert!(view.left[1].starts_with("60 fps"), "{}", view.left[1]);
        assert!(view
            .left
            .contains(&"Facing: south (Towards positive Z) (0.0 / 0.0)".to_owned()));
        assert!(view.right[0].starts_with("Mem:  29% 300/1024MB"));
    }

    #[test]
    fn the_feet_come_from_the_game_not_from_the_camera() {
        // A sneaking player's eye is not 1.62 above the feet.
        let mut camera = Camera::default();
        camera.set_position(glam::Vec3::new(1.5, 65.27, -2.0));
        let world = DebugWorld {
            feet: [1.5, 64.0, -2.0],
            ..DebugWorld::default()
        };
        let view = build(&frame(
            &camera,
            &VideoOptions::default(),
            &world,
            &AdapterSummary::default(),
        ));
        assert!(view
            .left
            .contains(&"XYZ: 1.500 / 64.00000 / -2.000".to_owned()));
    }

    #[test]
    fn hidden_entities_leave_the_rendered_count_and_fill_b() {
        let world = DebugWorld {
            loaded_entities: 9,
            ..DebugWorld::default()
        };
        let camera = Camera::default();
        let video = VideoOptions::default();
        let adapter = AdapterSummary::default();
        let mut frame = frame(&camera, &video, &world, &adapter);
        frame.hidden = 3;
        let left = build(&frame).left.join("\n");
        assert!(left.contains("E: 1/9, B: 3"), "{left}");
    }

    #[test]
    fn counts_biome_block_and_adapter_reach_the_screen() {
        let world = DebugWorld {
            loaded_entities: 9,
            chunk_cache: (441, 441),
            location: Some(umicraft_game::debug_f3::DebugLocation {
                biome: "Plains".to_owned(),
                light: 15,
                sky_light: 15,
                block_light: 0,
                local_difficulty: 1.5,
                day: 3,
            }),
            looking_at: Some(umicraft_game::debug_f3::LookedAtBlock {
                pos: [1, 2, 3],
                name: "minecraft:stone".to_owned(),
                properties: Vec::new(),
            }),
            ..DebugWorld::default()
        };
        let adapter = AdapterSummary {
            name: "Test GPU".to_owned(),
            vendor: "radv".to_owned(),
            backend: "Vulkan".to_owned(),
            backend_type: Some(wgpu::Backend::Vulkan),
            indirect: true,
        };
        let camera = Camera::default();
        let view = build(&frame(&camera, &VideoOptions::default(), &world, &adapter));
        let left = view.left.join("\n");
        assert!(left.contains("E: 4/9"), "{left}");
        assert!(left.contains("P: 17"), "{left}");
        assert!(left.contains("Biome: Plains"), "{left}");
        assert!(left.contains("Looking at: 1 2 3"), "{left}");
        assert!(view.right.contains(&"minecraft:stone".to_owned()));
        assert!(view.right.contains(&"Test GPU".to_owned()));
        assert!(view.right.contains(&"Display: 854x480 (radv)".to_owned()));
    }
}

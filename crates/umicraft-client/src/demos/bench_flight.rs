// SPDX-License-Identifier: MIT OR Apache-2.0

//! The flight benchmark (`--bench-flight`, perf 3 step P3-0a) and the A/B
//! switch run (`--bench-ab SWITCH`, P3-0b).
//!
//! `--bench-scene` uploads a fixed world once and orbits over it, which
//! measures drawing only. A flight measures what a player feels at a high
//! render distance: the camera flies a straight line at a constant speed over
//! the generated terrain of `--bench-scene`, and a stand-in for the server
//! sends the columns that enter the view distance (nearest first) and unloads
//! the ones that leave it, so meshing, uploads and drawing all run through the
//! real [`WorldView`] and mesh pool, as in a game.
//!
//! The path follows the wall clock (16 blocks a second, faster than
//! sprint-flying), not the frame index, so a slow client sees the same world
//! for longer, as a player would. The idea of fixed flights and of an
//! alternating A/B run comes from Horizon's public benchmark documentation
//! (`docs/sources.md`); the code is our own.
//!
//! Each frame waits for the GPU before the next starts, so a frame's time is
//! its CPU and GPU work added. With `--bench-pipelined` a frame waits only for
//! the GPU work of the frame before it, as a swapchain with a latency of one
//! does: the frame time is then the larger of the two, as in a game.
//!
//! The A/B run holds the camera at the end of the flight, turning slowly, and
//! times blocks of frames in the order B A A B, repeated, with the first
//! seconds after each switch left out. Each pair holds one block of each arm
//! next to each other, so a drift of the machine (heat, other programs,
//! streaming that ends) cancels in the paired difference.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::DVec3;
use umicraft_mesh::ChunkSnapshot;
use umicraft_render::{Camera, GpuTimings, Overlay, RenderEnvironment, Renderer, GROUP_NAMES};
use umicraft_world::{ChunkColumn, ChunkPos};

use super::bench_scene::{generate_column, parallel_map};
use crate::args::Args;
use crate::debug::metrics::FrameDistribution;
use crate::error::ClientError;
use crate::game::{ChunkEvent, RenderEvent};
use crate::meshing::pool::worker_count;
use crate::resources::terrain::TerrainTextures;
use crate::world_view::WorldView;

/// Length of the flight in blocks (12 chunks).
const FLIGHT_BLOCKS: f64 = 192.0;
/// Flight speed in blocks per second.
const FLIGHT_SPEED: f64 = 16.0;
/// Camera height above the bottom of the world.
const FLIGHT_HEIGHT: f64 = 90.0;
/// Camera pitch during the flight, in radians (looking a little down).
const FLIGHT_PITCH: f32 = -0.25;
/// Yaw that faces +x (`Camera::forward` is `(sin yaw, _, -cos yaw)`).
const YAW_EAST: f32 = std::f32::consts::FRAC_PI_2;
/// Longest wait for the start view to be meshed before the flight.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(120);
/// Frames left out at the start of every run (pipeline compilation).
const WARMUP_FRAMES: usize = 30;
/// Pairs of blocks of the A/B run.
const AB_PAIRS: usize = 8;
/// Two-sided 95 % Student's t for `AB_PAIRS - 1` degrees of freedom.
const T95_FOR_PAIRS: f32 = 2.365;
/// Seconds after a switch that are not measured.
const AB_DISCARD: Duration = Duration::from_secs(2);
/// Seconds measured in each block.
const AB_MEASURE: Duration = Duration::from_secs(4);

/// A renderer setting that `--bench-ab` compares; arm A is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchSwitch {
    /// Cave culling: A on (the default), B off.
    CaveCulling,
    /// Facing culling of the opaque terrain (P3-2f): A on (the default), B off.
    FaceCulling,
    /// Indirect multi-draw of the terrain (P3-2c): A on (the default), B off.
    MultiDraw,
}

impl BenchSwitch {
    /// Every switch name `--bench-ab` accepts, for the usage text.
    pub const NAMES: &'static str = "cave-culling, face-culling, multi-draw";

    /// Parses the name given to `--bench-ab`; `None` for an unknown one.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "cave-culling" => Some(Self::CaveCulling),
            "face-culling" => Some(Self::FaceCulling),
            "multi-draw" => Some(Self::MultiDraw),
            _ => None,
        }
    }

    /// The switch's name, as `--bench-ab` takes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::CaveCulling => "cave-culling",
            Self::FaceCulling => "face-culling",
            Self::MultiDraw => "multi-draw",
        }
    }

    /// What each arm sets, for the report: `(A, B)`.
    fn arms(self) -> (&'static str, &'static str) {
        match self {
            Self::CaveCulling | Self::FaceCulling | Self::MultiDraw => ("on", "off"),
        }
    }

    /// Sets the renderer to `arm`.
    fn apply(self, renderer: &mut Renderer, arm: Arm) {
        match self {
            Self::CaveCulling => renderer.set_cave_culling(arm == Arm::A),
            Self::FaceCulling => renderer.set_face_culling(arm == Arm::A),
            Self::MultiDraw => renderer.set_multi_draw(arm == Arm::A),
        }
    }
}

/// One side of an A/B comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arm {
    A,
    B,
}

/// The order of the A/B blocks: B A A B, repeated for `pairs` pairs.
///
/// Every pair (blocks `2k` and `2k + 1`) holds one block of each arm, and the
/// arm that goes first alternates, so neither arm always runs on a warmer or
/// quieter machine.
fn ab_order(pairs: usize) -> Vec<Arm> {
    const PATTERN: [Arm; 4] = [Arm::B, Arm::A, Arm::A, Arm::B];
    PATTERN.iter().copied().cycle().take(pairs * 2).collect()
}

/// The mean of a paired difference with its 95 % confidence half-width.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PairedDiff {
    mean: f32,
    half_width: f32,
}

impl PairedDiff {
    /// `b[k] - a[k]` over the pairs, with the half-width from Student's t at
    /// `t95` (the caller's t for `len - 1` degrees of freedom). `None` for
    /// fewer than two pairs or unequal lengths.
    fn of(a: &[f32], b: &[f32], t95: f32) -> Option<Self> {
        if a.len() != b.len() || a.len() < 2 {
            return None;
        }
        let diffs: Vec<f32> = b.iter().zip(a).map(|(b, a)| b - a).collect();
        let n = diffs.len() as f32;
        let mean = diffs.iter().sum::<f32>() / n;
        let variance = diffs.iter().map(|d| (d - mean).powi(2)).sum::<f32>() / (n - 1.0);
        Some(Self {
            mean,
            half_width: t95 * (variance / n).sqrt(),
        })
    }
}

/// The columns a stand-in server has sent, kept to the view distance.
#[derive(Debug, Default)]
struct Streamer {
    loaded: HashSet<ChunkPos>,
}

impl Streamer {
    /// Moves the loaded square to `reach` chunks around `centre`.
    ///
    /// Returns the columns to send, nearest to `centre` first (as a server's
    /// chunk queue does), and the columns to unload.
    fn update(&mut self, centre: ChunkPos, reach: i32) -> (Vec<ChunkPos>, Vec<ChunkPos>) {
        let within =
            |pos: &ChunkPos| (pos.x - centre.x).abs() <= reach && (pos.z - centre.z).abs() <= reach;
        let unload: Vec<ChunkPos> = self.loaded.iter().copied().filter(|p| !within(p)).collect();
        for pos in &unload {
            self.loaded.remove(pos);
        }
        let mut load: Vec<ChunkPos> = (-reach..=reach)
            .flat_map(|dz| (-reach..=reach).map(move |dx| (dx, dz)))
            .map(|(dx, dz)| ChunkPos::new(centre.x + dx, centre.z + dz))
            .filter(|pos| !self.loaded.contains(pos))
            .collect();
        load.sort_unstable_by_key(|pos| {
            let (dx, dz) = (pos.x - centre.x, pos.z - centre.z);
            dx * dx + dz * dz
        });
        self.loaded.extend(load.iter().copied());
        (load, unload)
    }
}

/// The camera's offset from the start of the flight after `seconds`.
fn flight_offset(seconds: f64) -> DVec3 {
    DVec3::new((seconds * FLIGHT_SPEED).min(FLIGHT_BLOCKS), 0.0, 0.0)
}

/// What one frame cost.
#[derive(Debug, Clone, Copy, Default)]
struct FrameSample {
    frame_ms: f32,
    sync_ms: f32,
    render_ms: f32,
    /// GPU time per pass group of the latest timed frame, when the adapter
    /// has timestamps.
    gpu: Option<GpuTimings>,
    opaque_draws: u32,
    translucent_draws: u32,
    /// Terrain vertices drawn: opaque, translucent.
    vertices: (u64, u64),
}

/// Everything a frame of the flight needs.
struct Bench {
    renderer: Renderer,
    world_view: WorldView,
    columns: HashMap<ChunkPos, Arc<ChunkColumn>>,
    streamer: Streamer,
    chunks_tx: Sender<ChunkEvent>,
    chunks_rx: Receiver<ChunkEvent>,
    frames_rx: Receiver<RenderEvent>,
    camera: Camera,
    overlay: Overlay,
    reach: i32,
    /// Overlap a frame's CPU work with the previous frame's GPU work, as a
    /// game does, instead of waiting for the GPU after every frame.
    pipelined: bool,
}

impl Bench {
    /// Sends the columns that entered the view and unloads those that left.
    fn stream(&mut self) -> Result<(), ClientError> {
        let eye = self.camera.eye();
        let centre = ChunkPos::new(
            (eye.x.floor() as i32).div_euclid(16),
            (eye.z.floor() as i32).div_euclid(16),
        );
        let (load, unload) = self.streamer.update(centre, self.reach);
        let closed = |_| ClientError::Worker("bench chunk channel closed".into());
        for pos in unload {
            self.chunks_tx
                .send(ChunkEvent {
                    world: 0,
                    pos,
                    snapshot: None,
                })
                .map_err(closed)?;
        }
        for pos in load {
            let neighbours = (-1..=1)
                .flat_map(|dz| (-1..=1).map(move |dx| ChunkPos::new(pos.x + dx, pos.z + dz)))
                .filter_map(|neighbour| self.columns.get(&neighbour));
            let snapshot = ChunkSnapshot::from_columns(pos, neighbours.map(Arc::clone));
            self.chunks_tx
                .send(ChunkEvent {
                    world: 0,
                    pos,
                    snapshot: Some(snapshot),
                })
                .map_err(closed)?;
        }
        Ok(())
    }

    /// Streams, syncs, draws and waits for one frame, and times it.
    fn frame(&mut self) -> Result<FrameSample, ClientError> {
        let begin = Instant::now();
        self.stream()?;
        self.world_view.focus_on(&self.camera);
        let sync_start = Instant::now();
        self.world_view
            .sync(&self.frames_rx, &self.chunks_rx, &mut self.renderer);
        let sync_ms = sync_start.elapsed().as_secs_f32() * 1000.0;
        let render_start = Instant::now();
        self.renderer.render(&self.camera, &self.overlay)?;
        let render_ms = render_start.elapsed().as_secs_f32() * 1000.0;
        if self.pipelined {
            self.renderer.wait_previous_frame();
        } else {
            self.renderer.wait_idle();
        }
        let draws = self.renderer.draw_calls();
        Ok(FrameSample {
            frame_ms: begin.elapsed().as_secs_f32() * 1000.0,
            sync_ms,
            render_ms,
            gpu: self.renderer.gpu_timings(),
            opaque_draws: draws.opaque,
            translucent_draws: draws.translucent,
            vertices: self.renderer.visible_terrain_vertices(),
        })
    }

    /// The columns sent and not yet meshed.
    fn unmeshed(&self) -> usize {
        self.streamer
            .loaded
            .iter()
            .filter(|pos| !self.world_view.is_meshed(**pos))
            .count()
    }

    /// Draws frames until every loaded column is meshed.
    fn settle(&mut self) -> Result<Duration, ClientError> {
        let start = Instant::now();
        loop {
            self.frame()?;
            if self.unmeshed() == 0 {
                return Ok(start.elapsed());
            }
            if start.elapsed() > SETTLE_TIMEOUT {
                return Err(ClientError::Worker(format!(
                    "bench flight: {} columns still unmeshed after {} s",
                    self.unmeshed(),
                    SETTLE_TIMEOUT.as_secs()
                )));
            }
        }
    }
}

/// Generates every column the flight can load, plus the ring the mesher reads.
fn generate_strip(origin: ChunkPos, reach: i32) -> HashMap<ChunkPos, Arc<ChunkColumn>> {
    let span = reach + 1;
    let length = (FLIGHT_BLOCKS / 16.0).ceil() as i32;
    let positions: Vec<ChunkPos> = (-span..=span)
        .flat_map(|dz| {
            (-span..=length + span).map(move |dx| ChunkPos::new(origin.x + dx, origin.z + dz))
        })
        .collect();
    parallel_map(&positions, |pos| {
        (*pos, Arc::new(generate_column(*pos, origin)))
    })
    .into_iter()
    .collect()
}

/// Runs the flight, then the A/B run when `--bench-ab` names a switch, and
/// prints the report.
///
/// # Errors
/// Renderer creation or a draw failure; [`ClientError::Worker`] when the mesh
/// workers cannot start or the start view is not meshed in time.
pub fn run(args: &Args) -> Result<(), ClientError> {
    let origin = ChunkPos::new(
        args.bench_origin.div_euclid(16),
        args.bench_origin.div_euclid(16),
    );
    let reach = i32::from(args.view_distance);
    let mut renderer = Renderer::new_offscreen(args.width, args.height)?;
    let installed = TerrainTextures::load().install(&mut renderer);
    renderer.set_environment(RenderEnvironment::new(
        0,
        args.time,
        0.0,
        args.view_distance,
    ));
    let workers = worker_count(args.bench_workers);
    let world_view = WorldView::new(&installed, workers)?;
    let gen_start = Instant::now();
    let columns = generate_strip(origin, reach);
    let gen_ms = gen_start.elapsed().as_secs_f32() * 1000.0;
    // The game thread's frames are not simulated: an empty, closed channel.
    let (_, frames_rx) = channel::<RenderEvent>();
    let (chunks_tx, chunks_rx) = channel::<ChunkEvent>();
    let mut camera = Camera::default();
    camera.set_aspect(args.width, args.height);
    camera.yaw = YAW_EAST;
    camera.pitch = FLIGHT_PITCH;
    let start_eye = DVec3::new(
        f64::from(origin.x * 16) + 8.0,
        FLIGHT_HEIGHT,
        f64::from(origin.z * 16) + 8.0,
    );
    camera.set_eye(start_eye);
    let mut bench = Bench {
        renderer,
        world_view,
        columns,
        streamer: Streamer::default(),
        chunks_tx,
        chunks_rx,
        frames_rx,
        camera,
        overlay: Overlay::new(args.width, args.height),
        reach,
        pipelined: args.bench_pipelined,
    };

    let settle = bench.settle()?;
    for _ in 0..WARMUP_FRAMES {
        bench.frame()?;
    }
    let flight_start = Instant::now();
    let mut flight = Vec::new();
    loop {
        let seconds = flight_start.elapsed().as_secs_f64();
        bench.camera.set_eye(start_eye + flight_offset(seconds));
        flight.push(bench.frame()?);
        if seconds * FLIGHT_SPEED >= FLIGHT_BLOCKS {
            break;
        }
    }
    let unmeshed_at_end = bench.unmeshed();

    let mut text = String::new();
    let _ = writeln!(
        text,
        "bench flight: view distance {reach}, {}x{}, origin {}, {FLIGHT_BLOCKS} blocks at {FLIGHT_SPEED} blocks/s, {workers} mesh workers, {}",
        args.width,
        args.height,
        args.bench_origin,
        if args.bench_pipelined {
            "pipelined (one frame in flight)"
        } else {
            "serial (GPU waited every frame)"
        },
    );
    let _ = writeln!(
        text,
        "adapter: {}, submit thread {}",
        bench.renderer.adapter().name,
        if bench.renderer.submit_threaded() {
            "on"
        } else {
            "off"
        }
    );
    let _ = writeln!(
        text,
        "world: {} columns generated in {gen_ms:.0} ms, start view meshed in {:.0} ms",
        bench.columns.len(),
        settle.as_secs_f32() * 1000.0
    );
    write_samples(&mut text, "flight", &flight);
    let _ = writeln!(
        text,
        "after the flight: {} columns loaded, {unmeshed_at_end} not meshed yet",
        bench.streamer.loaded.len()
    );

    if let Some(switch) = args.bench_ab {
        run_ab(
            &mut bench,
            switch,
            start_eye + flight_offset(f64::MAX),
            &mut text,
        )?;
    }
    print!("{text}");
    Ok(())
}

/// Times the blocks of the A/B run at `eye` and appends the comparison.
fn run_ab(
    bench: &mut Bench,
    switch: BenchSwitch,
    eye: DVec3,
    text: &mut String,
) -> Result<(), ClientError> {
    bench.camera.set_eye(eye);
    let mut frame_means = (Vec::new(), Vec::new());
    let mut gpu_means = (Vec::new(), Vec::new());
    for arm in ab_order(AB_PAIRS) {
        switch.apply(&mut bench.renderer, arm);
        let block_start = Instant::now();
        let mut samples = Vec::new();
        loop {
            let elapsed = block_start.elapsed();
            if elapsed >= AB_DISCARD + AB_MEASURE {
                break;
            }
            // The same slow turn in every block, so both arms see the same views.
            bench.camera.yaw = YAW_EAST + 0.25 * elapsed.as_secs_f32();
            let sample = bench.frame()?;
            if elapsed >= AB_DISCARD {
                samples.push(sample);
            }
        }
        let frame_mean = mean(samples.iter().map(|s| s.frame_ms));
        let gpu_mean = mean(samples.iter().filter_map(|s| s.gpu.map(|t| t.total_ms())));
        let (frames, gpus) = match arm {
            Arm::A => (&mut frame_means.0, &mut gpu_means.0),
            Arm::B => (&mut frame_means.1, &mut gpu_means.1),
        };
        frames.push(frame_mean);
        gpus.push(gpu_mean);
    }
    switch.apply(&mut bench.renderer, Arm::A);

    let (a_name, b_name) = switch.arms();
    let _ = writeln!(
        text,
        "a/b {}: A = {a_name}, B = {b_name}, {AB_PAIRS} pairs of {} s blocks (B A A B), {} s discarded after each switch",
        switch.name(),
        AB_MEASURE.as_secs(),
        AB_DISCARD.as_secs()
    );
    for (label, (a, b)) in [("frame ms", &frame_means), ("gpu ms", &gpu_means)] {
        let mean_a = mean(a.iter().copied());
        let mean_b = mean(b.iter().copied());
        let diff = PairedDiff::of(a, b, T95_FOR_PAIRS).map_or("n/a".to_string(), |d| {
            format!("{:+.3} ± {:.3}", d.mean, d.half_width)
        });
        let _ = writeln!(
            text,
            "  {label}: A {mean_a:.3}  B {mean_b:.3}  B - A {diff} (95 % CI)"
        );
    }
    Ok(())
}

/// The mean of `values`; 0 when empty.
fn mean(values: impl Iterator<Item = f32>) -> f32 {
    let (sum, count) = values.fold((0.0, 0_u32), |(sum, count), v| (sum + v, count + 1));
    if count == 0 {
        0.0
    } else {
        sum / count as f32
    }
}

/// Appends the frame, CPU, GPU and draw figures of `samples`.
fn write_samples(text: &mut String, label: &str, samples: &[FrameSample]) {
    let frame_ms: Vec<f32> = samples.iter().map(|s| s.frame_ms).collect();
    if let Some(dist) = FrameDistribution::of(&frame_ms) {
        let _ = writeln!(
            text,
            "{label} frame ms ({} frames): mean {:.2}  p50 {:.2}  p95 {:.2}  p99 {:.2}  p99.9 {:.2}  max {:.2}",
            samples.len(),
            dist.mean_ms,
            dist.p50_ms,
            dist.p95_ms,
            dist.p99_ms,
            dist.p99_9_ms,
            dist.max_ms
        );
        let _ = writeln!(
            text,
            "{label} fps: mean {:.1}  1% low {:.1}  0.1% low {:.1}",
            dist.mean_fps, dist.fps_1_low, dist.fps_0_1_low
        );
    }
    let gpu: Vec<GpuTimings> = samples.iter().filter_map(|s| s.gpu).collect();
    let gpu_text = if gpu.is_empty() {
        "n/a".to_string()
    } else {
        format!("{:.2}", mean(gpu.iter().map(GpuTimings::total_ms)))
    };
    let _ = writeln!(
        text,
        "{label} mean ms: sync {:.2}  render cpu {:.2}  gpu {gpu_text}",
        mean(samples.iter().map(|s| s.sync_ms)),
        mean(samples.iter().map(|s| s.render_ms)),
    );
    if !gpu.is_empty() {
        let mut groups = String::new();
        for (index, name) in GROUP_NAMES.iter().enumerate() {
            let _ = write!(
                groups,
                "  {name} {:.2}",
                mean(gpu.iter().map(|t| t.ms[index]))
            );
        }
        let _ = writeln!(text, "{label} gpu ms per pass:{groups}");
    }
    let _ = writeln!(
        text,
        "{label} draws/frame (mean): opaque {:.0}  translucent {:.0}",
        mean(samples.iter().map(|s| s.opaque_draws as f32)),
        mean(samples.iter().map(|s| s.translucent_draws as f32)),
    );
    let _ = writeln!(
        text,
        "{label} terrain vertices/frame (mean): opaque {:.0}  translucent {:.0}",
        mean(samples.iter().map(|s| s.vertices.0 as f32)),
        mean(samples.iter().map(|s| s.vertices.1 as f32)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ab_pair_holds_one_block_of_each_arm() {
        let order = ab_order(AB_PAIRS);
        assert_eq!(order.len(), AB_PAIRS * 2);
        for pair in order.chunks(2) {
            assert_ne!(pair[0], pair[1]);
        }
        assert_eq!(&order[..4], &[Arm::B, Arm::A, Arm::A, Arm::B]);
    }

    #[test]
    fn the_paired_difference_cancels_a_drift() {
        // A drift of +1 ms per pair, the same in both arms, and B 0.5 ms slower.
        let a = [1.0, 2.0, 3.0, 4.0];
        let b = [1.5, 2.5, 3.5, 4.5];
        let diff = PairedDiff::of(&a, &b, 3.182).expect("four pairs");
        assert!((diff.mean - 0.5).abs() < 1e-6);
        assert!(diff.half_width.abs() < 1e-6);
        assert_eq!(PairedDiff::of(&a[..1], &b[..1], 1.0), None);
        assert_eq!(PairedDiff::of(&a, &b[..3], 1.0), None);
    }

    #[test]
    fn the_streamer_sends_nearest_first_and_unloads_what_leaves() {
        let mut streamer = Streamer::default();
        let (load, unload) = streamer.update(ChunkPos::new(0, 0), 2);
        assert_eq!(load.len(), 25);
        assert_eq!(load[0], ChunkPos::new(0, 0));
        assert!(unload.is_empty());

        let (load, unload) = streamer.update(ChunkPos::new(1, 0), 2);
        assert_eq!(load.len(), 5);
        assert!(load.iter().all(|pos| pos.x == 3));
        assert_eq!(load[0], ChunkPos::new(3, 0));
        assert_eq!(unload.len(), 5);
        assert!(unload.iter().all(|pos| pos.x == -2));
        assert_eq!(streamer.loaded.len(), 25);
    }

    #[test]
    fn the_flight_stops_at_its_end() {
        assert_eq!(flight_offset(0.0), DVec3::ZERO);
        assert_eq!(flight_offset(1.0).x, FLIGHT_SPEED);
        assert_eq!(flight_offset(1e9).x, FLIGHT_BLOCKS);
    }

    #[test]
    fn switch_names_round_trip() {
        assert_eq!(
            BenchSwitch::parse(BenchSwitch::CaveCulling.name()),
            Some(BenchSwitch::CaveCulling)
        );
        assert_eq!(BenchSwitch::parse("gpu-culling"), None);
    }

    #[test]
    fn the_mean_of_nothing_is_zero() {
        assert_eq!(mean(std::iter::empty()), 0.0);
        assert_eq!(mean([1.0, 3.0].into_iter()), 2.0);
    }
}

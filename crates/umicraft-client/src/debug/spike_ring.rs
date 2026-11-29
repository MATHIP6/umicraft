// SPDX-License-Identifier: MIT OR Apache-2.0

//! The slow-frame ring (`UMICRAFT_SPIKES=MS`, perf 3 step P3-0c).
//!
//! The F3 CPU line smooths the stages of a frame, so a single long frame
//! leaves no trace in it. With `UMICRAFT_SPIKES=20` the window keeps the last
//! [`CAPACITY`] frames longer than 20 ms, each with its CPU stages (the laps
//! of [`CpuSplit`](super::cpu_split::CpuSplit)) and the chunk meshes it
//! uploaded, and logs them when the game exits. A frame whose stages add up to
//! much less than its wall time waited: for the GPU, the display or the
//! frame limiter. Nothing is recorded or logged without the variable.
//!
//! The idea comes from Horizon's `HORIZON_SPIKES` ring (`docs/sources.md`);
//! the code is our own.

use std::collections::VecDeque;
use std::fmt::Write as _;

use super::cpu_split::STAGE_NAMES;

/// The environment variable that turns the ring on, in milliseconds.
pub const SPIKES_VAR: &str = "UMICRAFT_SPIKES";

/// Slow frames kept: the newest ones win.
pub const CAPACITY: usize = 256;

/// One frame over the threshold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spike {
    /// The frame's number since the window opened.
    pub frame: u64,
    /// From the start of this frame to the start of the next, in ms.
    pub wall_ms: f32,
    /// The CPU stages, in microseconds, in the order of [`STAGE_NAMES`].
    pub stages_us: [f32; 4],
    /// Chunk meshes uploaded in the frame.
    pub uploads: usize,
}

/// The frame that ended, waiting for the next frame's start to know its
/// wall time.
#[derive(Debug, Clone, Copy)]
struct Ended {
    stages_us: [f32; 4],
    uploads: usize,
}

/// The ring of slow frames.
#[derive(Debug)]
pub struct SpikeRing {
    threshold_ms: f32,
    frames: u64,
    ended: Option<Ended>,
    spikes: VecDeque<Spike>,
}

impl SpikeRing {
    /// A ring that keeps frames longer than `threshold_ms`.
    #[must_use]
    pub fn new(threshold_ms: f32) -> Self {
        Self {
            threshold_ms,
            frames: 0,
            ended: None,
            spikes: VecDeque::with_capacity(CAPACITY),
        }
    }

    /// The ring `UMICRAFT_SPIKES` asks for; `None` when it is unset or not a
    /// positive number of milliseconds.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        Self::from_setting(std::env::var(SPIKES_VAR).ok().as_deref())
    }

    /// Parses the value of [`SPIKES_VAR`].
    fn from_setting(value: Option<&str>) -> Option<Self> {
        let threshold: f32 = value?.trim().parse().ok()?;
        (threshold.is_finite() && threshold > 0.0).then(|| Self::new(threshold))
    }

    /// Records the stages of the frame that just ended; its wall time comes
    /// with the next [`SpikeRing::frame_started`].
    pub fn frame_ended(&mut self, stages_us: [f32; 4], uploads: usize) {
        self.ended = Some(Ended { stages_us, uploads });
    }

    /// A new frame starts `wall_ms` after the previous one did: the previous
    /// one is kept if it was slow.
    pub fn frame_started(&mut self, wall_ms: f32) {
        let Some(ended) = self.ended.take() else {
            return;
        };
        self.frames += 1;
        if wall_ms <= self.threshold_ms {
            return;
        }
        if self.spikes.len() == CAPACITY {
            self.spikes.pop_front();
        }
        self.spikes.push_back(Spike {
            frame: self.frames,
            wall_ms,
            stages_us: ended.stages_us,
            uploads: ended.uploads,
        });
    }

    /// The report logged at exit: one line per slow frame, slowest first.
    #[must_use]
    pub fn report(&self) -> String {
        let mut sorted: Vec<&Spike> = self.spikes.iter().collect();
        sorted.sort_by(|a, b| b.wall_ms.total_cmp(&a.wall_ms));
        let mut text = format!(
            "{} frames over {} ms out of {} (last {CAPACITY} kept), slowest first:\n",
            self.spikes.len(),
            self.threshold_ms,
            self.frames
        );
        for spike in sorted {
            let cpu_ms: f32 = spike.stages_us.iter().sum::<f32>() / 1000.0;
            let stages: Vec<String> = STAGE_NAMES
                .iter()
                .zip(spike.stages_us)
                .map(|(name, us)| format!("{name} {:.2}", us / 1000.0))
                .collect();
            let _ = writeln!(
                text,
                "  frame {}: {:.2} ms, cpu {cpu_ms:.2} ({}), waited {:.2}, {} uploads",
                spike.frame,
                spike.wall_ms,
                stages.join(", "),
                (spike.wall_ms - cpu_ms).max(0.0),
                spike.uploads
            );
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_positive_number_turns_it_on() {
        assert!(SpikeRing::from_setting(None).is_none());
        assert!(SpikeRing::from_setting(Some("fast")).is_none());
        assert!(SpikeRing::from_setting(Some("0")).is_none());
        assert!(SpikeRing::from_setting(Some("-3")).is_none());
        let ring = SpikeRing::from_setting(Some(" 20 ")).expect("20 ms");
        assert_eq!(ring.threshold_ms, 20.0);
    }

    #[test]
    fn a_slow_frame_is_kept_with_the_stages_it_ended_with() {
        let mut ring = SpikeRing::new(20.0);
        ring.frame_started(50.0); // No frame ended yet: nothing to time.
        ring.frame_ended([1000.0, 2000.0, 0.0, 3000.0], 4);
        ring.frame_started(10.0);
        ring.frame_ended([5000.0, 0.0, 0.0, 25_000.0], 7);
        ring.frame_started(40.0);
        let spikes: Vec<&Spike> = ring.spikes.iter().collect();
        assert_eq!(spikes.len(), 1);
        assert_eq!(spikes[0].frame, 2);
        assert_eq!(spikes[0].wall_ms, 40.0);
        assert_eq!(spikes[0].uploads, 7);
        assert_eq!(spikes[0].stages_us[3], 25_000.0);
    }

    #[test]
    fn the_ring_keeps_the_newest_frames() {
        let mut ring = SpikeRing::new(1.0);
        for _ in 0..CAPACITY + 10 {
            ring.frame_ended([0.0; 4], 0);
            ring.frame_started(5.0);
        }
        assert_eq!(ring.spikes.len(), CAPACITY);
        assert_eq!(ring.spikes.front().map(|s| s.frame), Some(11));
    }

    #[test]
    fn the_report_puts_the_slowest_first_and_shows_the_wait() {
        let mut ring = SpikeRing::new(10.0);
        ring.frame_ended([2000.0, 0.0, 0.0, 3000.0], 1);
        ring.frame_started(30.0);
        ring.frame_ended([0.0; 4], 0);
        ring.frame_started(80.0);
        let report = ring.report();
        let first = report.lines().nth(1).expect("a line per spike");
        assert!(first.contains("frame 2: 80.00 ms"), "{report}");
        assert!(
            report.contains(
                "cpu 5.00 (world 2.00, hud 0.00, scene 0.00, render 3.00), waited 25.00, 1 uploads"
            ),
            "{report}"
        );
    }
}

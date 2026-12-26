// SPDX-License-Identifier: MIT OR Apache-2.0

//! The "Toggle Cinematic Camera" key (MCP `GameSettings.smoothCamera`).
//!
//! `EntityRenderer` gathers the turns of a tick, filters them once per tick
//! (`MouseFilter`) and spreads the filtered turn over the frames of the next
//! one. Deviation: the reference forgets what is left of a turn when a tick
//! starts between two frames, which loses more of it at a low frame rate; here
//! every filtered turn is given out in full.

use std::time::{Duration, Instant};

use crate::game::TICK;

/// The ticks caught up after a stall; what came before is forgotten.
const MAX_TICKS: u32 = 10;

/// `net.minecraft.util.MouseFilter`: follows the sum of its inputs with a lag.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct MouseFilter {
    target: f32,
    reached: f32,
    speed: f32,
}

impl MouseFilter {
    /// Adds `input` to the target and returns the step towards it.
    fn smooth(&mut self, input: f32, rate: f32) -> f32 {
        self.target += input;
        let mut step = (self.target - self.reached) * rate;
        self.speed += (step - self.speed) * 0.5;
        if (step > 0.0 && step > self.speed) || (step < 0.0 && step < self.speed) {
            step = self.speed;
        }
        self.reached += step;
        step
    }
}

/// One axis of the look: its filter and the turn being given out.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Axis {
    filter: MouseFilter,
    /// The turns of this tick, before the filter.
    gathered: f32,
    /// The filtered turn of the last tick.
    step: f32,
    /// The turn given out but not taken yet.
    pending: f32,
}

/// The smooth camera while it is on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmoothCamera {
    /// Yaw and pitch.
    axes: [Axis; 2],
    /// When the current tick started, and how much of its step is given out.
    tick_start: Instant,
    given: f32,
}

impl SmoothCamera {
    /// A camera at rest, switched on at `now`.
    #[must_use]
    pub fn new(now: Instant) -> Self {
        Self {
            axes: [Axis::default(); 2],
            tick_start: now,
            given: 0.0,
        }
    }

    /// Adds the `turn` of the mouse (yaw, pitch) and moves on to `now`.
    /// `factor` is the sensitivity factor of the turn: a higher sensitivity
    /// also follows the mouse faster.
    pub fn advance(&mut self, turn: (f32, f32), factor: f32, now: Instant) {
        self.axes[0].gathered += turn.0;
        self.axes[1].gathered += turn.1;
        let mut ticks = 0;
        while now.duration_since(self.tick_start) >= TICK {
            if ticks == MAX_TICKS {
                self.tick_start = now;
                break;
            }
            self.give(1.0);
            for axis in &mut self.axes {
                let gathered = std::mem::take(&mut axis.gathered);
                axis.step = axis.filter.smooth(gathered, 0.05 * factor);
            }
            self.tick_start += TICK;
            self.given = 0.0;
            ticks += 1;
        }
        self.give(fraction(now.duration_since(self.tick_start)));
    }

    /// Gives out the step of the tick up to `partial`.
    fn give(&mut self, partial: f32) {
        for axis in &mut self.axes {
            axis.pending += axis.step * (partial - self.given);
        }
        self.given = partial;
    }

    /// The turn (yaw, pitch) waiting to be applied.
    #[must_use]
    pub fn turn(&self) -> (f32, f32) {
        (self.axes[0].pending, self.axes[1].pending)
    }

    /// Forgets the waiting turn once the game took it.
    pub fn consume(&mut self) {
        for axis in &mut self.axes {
            axis.pending = 0.0;
        }
    }
}

/// The part of a tick `elapsed` is.
fn fraction(elapsed: Duration) -> f32 {
    elapsed.as_secs_f32() / TICK.as_secs_f32()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The turn given out by `frames` frames of `frame_ms` after one mouse
    /// turn of 90 degrees.
    fn turned(frames: u32, frame_ms: u64) -> f32 {
        let start = Instant::now();
        let mut camera = SmoothCamera::new(start);
        let mut total = 0.0;
        for frame in 1..=frames {
            let turn = if frame == 1 { 90.0 } else { 0.0 };
            let now = start + Duration::from_millis(u64::from(frame) * frame_ms);
            camera.advance((turn, 0.0), 1.0, now);
            total += camera.turn().0;
            camera.consume();
        }
        total
    }

    #[test]
    fn a_turn_starts_slowly_and_ends_where_the_mouse_went() {
        let early = turned(20, 10);
        assert!(early > 0.0 && early < 15.0, "{early}");
        let late = turned(2_000, 10);
        assert!((late - 90.0).abs() < 0.5, "{late}");
    }

    #[test]
    fn the_frame_rate_does_not_change_the_turn() {
        let (fast, slow) = (turned(400, 5), turned(50, 40));
        assert!((fast - slow).abs() < 0.5, "{fast} {slow}");
    }

    #[test]
    fn a_turn_the_game_did_not_take_waits() {
        let start = Instant::now();
        let mut camera = SmoothCamera::new(start);
        camera.advance((90.0, 45.0), 1.0, start + TICK);
        camera.advance((0.0, 0.0), 1.0, start + TICK * 2);
        let waiting = camera.turn();
        camera.advance((0.0, 0.0), 1.0, start + TICK * 3);
        assert!(camera.turn().0 > waiting.0 && waiting.0 > 0.0);
        assert!((camera.turn().0 - camera.turn().1 * 2.0).abs() < 1e-3);
    }

    #[test]
    fn a_long_stall_does_not_replay_every_tick() {
        let start = Instant::now();
        let mut camera = SmoothCamera::new(start);
        let late = start + Duration::from_secs(3_600);
        camera.advance((90.0, 0.0), 1.0, late);
        assert_eq!(camera.tick_start, late);
    }
}

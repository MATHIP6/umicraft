// SPDX-License-Identifier: MIT OR Apache-2.0

//! `Barrier`: the barrier icon a creative player holding one sees in each
//! barrier block around.

use glam::DVec3;
use umicraft_core::java_random::JavaRandom;

use crate::particles::particle::{Layer, Particle, Texture};

/// The barrier item (`Blocks.barrier`).
const BARRIER: u16 = 166;
/// How long the icon stays, in ticks.
const LIFE: u32 = 80;
/// The quad is one block wide (`0.5F` in `renderParticle`), whatever the
/// scale drawn by the constructor.
const SCALE: f32 = 5.0;

/// `new Barrier(...)`: motionless and white, with the particle picture of the
/// barrier item.
#[must_use]
pub fn create(position: DVec3, rng: &mut JavaRandom) -> Particle {
    let mut particle = Particle::with_velocity(position, DVec3::ZERO, rng);
    particle.motion = DVec3::ZERO;
    particle.max_age = LIFE;
    particle.scale = SCALE;
    particle.layer = Layer::Terrain;
    particle.texture = Texture::ItemIcon { id: BARRIER };
    particle
}

#[cfg(test)]
mod tests {
    use super::*;
    use umicraft_world::World;

    #[test]
    fn a_marker_stays_still_for_eighty_ticks() {
        let start = DVec3::new(0.5, 64.5, 0.5);
        let mut marker = create(start, &mut JavaRandom::new(3));
        let world = World::new(0);
        for _ in 0..LIFE {
            marker.tick(&world);
            assert!(!marker.dead);
        }
        assert_eq!(marker.position, start);
        marker.tick(&world);
        assert!(marker.dead);
    }
}

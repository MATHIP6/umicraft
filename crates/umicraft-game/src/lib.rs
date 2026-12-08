// SPDX-License-Identifier: MIT OR Apache-2.0

//! # umicraft-game
//!
//! The pure game logic of a 1.8 client: the movement rules, the block
//! collision, the client-side prediction with server reconciliation, the 20 Hz
//! tick and the block ray cast.
//!
//! The crate has no I/O, no GPU, no async runtime and no networking: it only
//! depends on [`umicraft_world`] for the block lookups and on `glam` for the
//! maths. That keeps the physics testable without a server and without a
//! window, which is what the physics conformance tests of spec §11 need.
//!
//! ```
//! use umicraft_game::{GameState, InputIntent};
//! use umicraft_world::World;
//!
//! let world = World::new(0);
//! let mut state = GameState::new(glam::DVec3::new(0.0, 64.0, 0.0));
//! state.tick(&InputIntent::walking(0.0), &world);
//! let view = state.interpolated(0.5);
//! assert_eq!(view.yaw, 0.0);
//! ```
//!
//! ## The tick
//!
//! [`GameState::tick`] advances the simulation by exactly one tick. It reads
//! no wall clock and uses no randomness: the same [`InputIntent`] sequence
//! against the same world always produces the same trajectory.
//!
//! The rules are the 1.8 ones and every constant is cited in
//! `docs/sources.md`; the physics itself is documented in [`physics`], the
//! collision in [`collision`], the block geometry in [`shapes`], the
//! reconciliation in [`prediction`], the block targeting in [`raycast`] and
//! the gamemodes in [`gamemode`], the block interaction rules in
//! [`interaction`], the serverbound packets of a tick in [`traffic`] and the protocol state kept
//! for later milestones (tab list, scoreboard, effects, border, titles) in
//! [`server`].

pub mod achievements;
mod block_data;
pub mod chat;
pub mod collision;
pub mod combat;
pub mod debug_f3;
pub mod digging;
pub mod editors;
pub mod enchantments;
pub mod entity;
pub mod gamemode;
pub mod hand;
mod hand_map;
pub mod hud;
pub mod input;
pub mod interaction;
pub mod inventory;
pub mod item_nbt;
pub mod item_use;
pub mod items;
pub mod legacy;
pub mod media;
pub mod movement;
pub mod mth;
pub mod nbt;
pub mod particles;
pub mod physics;
pub mod pick;
pub mod piston;
mod piston_shape;
pub mod placement;
pub mod player_list;
pub mod prediction;
pub mod raycast;
pub mod riding;
pub mod scoreboard;
pub mod selection;
pub mod server;
pub mod shapes;
pub mod sound;
pub mod title;
pub mod traffic;
pub mod view;
pub mod worldedit_cui;

use glam::{DVec3, Vec3};

pub use entity::{
    BossInfo, BossTracker, EntityFlags, EntityId, EntityItem, EntityKind, EntityRecord,
    EntityRenderSnapshot, EntityStore,
};
pub use input::InputIntent;
pub use physics::{PhysicsOverride, Player};
pub use prediction::{PendingTick, PredictionHistory};
pub use shapes::{Aabb, BlockSource};

/// The distance within which a server correction is matched against a
/// pending tick.
///
/// The server does not tell the client which tick a correction belongs to, so
/// the closest recorded position is used. The tolerance keeps a teleport
/// (which is far away from any predicted position) from being mistaken for a
/// normal correction.
pub const BASE_MATCH_TOLERANCE: f64 = 1.0;

/// An authoritative correction from the server.
///
/// The client receives it with `Player Position and Look` (0x08) or
/// `Entity Teleport` (0x18) and applies it on the game thread.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ServerCorrection {
    /// The authoritative X of the player's feet.
    pub x: f64,
    /// The authoritative Y of the player's feet.
    pub y: f64,
    /// The authoritative Z of the player's feet.
    pub z: f64,
    /// The authoritative horizontal view angle in degrees, as the packet
    /// carries it.
    pub yaw: f32,
    /// The authoritative vertical view angle in degrees.
    pub pitch: f32,
    /// Whether the server has the player on the ground.
    pub on_ground: bool,
}

impl ServerCorrection {
    /// Creates a correction.
    #[must_use]
    pub const fn new(x: f64, y: f64, z: f64, yaw: f32, pitch: f32, on_ground: bool) -> Self {
        Self {
            x,
            y,
            z,
            yaw,
            pitch,
            on_ground,
        }
    }

    /// The authoritative position of the player's feet.
    #[must_use]
    pub fn position(&self) -> DVec3 {
        DVec3::new(self.x, self.y, self.z)
    }
}

/// What the renderer needs: plain data, no game types.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderState {
    /// The camera position in world space, in f64: the eye in the first person, the
    /// orbit around it in the third.
    pub position: DVec3,
    /// The eye position the third-person camera orbits, equal to `position`
    /// in the first person. The renderer interpolates it between ticks and
    /// adds the orbit offset of the newest look, as `EntityRenderer.orientCamera`
    /// places the camera from the interpolated eye and the current angles.
    pub eye: DVec3,
    /// The orbit offset (camera minus eye) the same angles give from the eye
    /// of the previous tick. The offset from the current eye is
    /// `position - eye`; the renderer blends the two over the tick, which
    /// follows the clear distance of the wall rays as `orientCamera` casts
    /// them every frame from the interpolated eye.
    pub orbit_start: Vec3,
    /// The horizontal view angle in radians.
    pub yaw: f32,
    /// The vertical view angle in radians.
    pub pitch: f32,
    /// Whether the player rests on the ground.
    pub on_ground: bool,
    /// The first-person view bobbing and field-of-view modifier.
    pub effects: view::ViewEffects,
}

/// The mutable game state owned by the game thread.
///
/// The state is not shared: it lives on the game thread and the render thread
/// only ever receives [`RenderState`] snapshots.
pub struct GameState {
    player: Player,
    previous_position: DVec3,
    tick: u64,
    history: PredictionHistory,
    stepper: sound::step::Stepper,
    sounds: sound::queue::SoundQueue,
    /// Wraps or replaces the walking step when a mod asks for it.
    physics: Option<Box<dyn PhysicsOverride>>,
}

impl std::fmt::Debug for GameState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GameState")
            .field("player", &self.player)
            .field("previous_position", &self.previous_position)
            .field("tick", &self.tick)
            .field("history", &self.history)
            .field("stepper", &self.stepper)
            .field("sounds", &self.sounds)
            .field("physics_override", &self.physics.is_some())
            .finish()
    }
}

impl GameState {
    /// Creates a game state for a player at the given feet position.
    #[must_use]
    pub fn new(position: DVec3) -> Self {
        Self {
            player: Player::new(position),
            previous_position: position,
            tick: 0,
            history: PredictionHistory::new(),
            stepper: sound::step::Stepper::new(),
            sounds: sound::queue::SoundQueue::new(),
            physics: None,
        }
    }

    /// Installs (or removes, with `None`) the [`PhysicsOverride`] that wraps
    /// the walking step of [`Self::tick`] and of the replay of
    /// [`Self::apply_correction`].
    pub fn set_physics(&mut self, physics: Option<Box<dyn PhysicsOverride>>) {
        self.physics = physics;
    }

    /// One walking step: the override when set, `physics::step` directly
    /// otherwise.
    fn step_player<S: BlockSource + ?Sized>(&mut self, intent: &InputIntent, world: &S) {
        match self.physics.as_mut() {
            None => physics::step(&mut self.player, intent, world),
            Some(over) => over.step(&mut self.player, intent, &mut |player| {
                physics::step(player, intent, world);
            }),
        }
    }

    /// Advances the simulation by exactly one tick.
    ///
    /// The intent is latched, the 1.8 movement rules are applied and the
    /// result is recorded in the pending-input history, so that a later
    /// server correction can be replayed.
    ///
    /// The function is deterministic: it reads no clock and uses no
    /// randomness.
    ///
    /// The tick allocates nothing: the pending-input history is a fixed
    /// capacity ring buffer and the physics only uses stack values.
    /// Only a sound cue allocates (its name), once per footstep.
    pub fn tick<S: BlockSource + ?Sized>(&mut self, intent: &InputIntent, world: &S) {
        self.previous_position = self.player.position;
        self.step_player(intent, world);
        self.sounds.record_steps(
            &mut self.stepper,
            &self.player,
            self.previous_position,
            world,
        );
        self.tick += 1;
        self.history.push(PendingTick {
            intent: *intent,
            position: self.player.position,
            velocity: self.player.velocity,
            on_ground: self.player.on_ground,
            yaw: self.player.yaw,
            pitch: self.player.pitch,
        });
    }

    /// Takes the sound cues produced since the last call, oldest first.
    ///
    /// The cues come from the player's own movement (footsteps, swimming,
    /// landing), from the digging and rain code that call
    /// [`GameState::queue_sound_cues`], and from the server's Sound Effect and
    /// Effect packets. The render thread plays them; the game state does no
    /// audio I/O. The client calls this once per tick on the game thread and
    /// forwards the cues to the render thread, which hands them to the audio
    /// thread (`umicraft-client::audio_bridge`).
    pub fn drain_sound_cues(&mut self) -> Vec<sound::cue::SoundCue> {
        self.sounds.drain()
    }

    /// Queues cues made outside the movement step, such as the break and hit
    /// sounds of the attack tick or the rain.
    pub fn queue_sound_cues(&mut self, cues: impl IntoIterator<Item = sound::cue::SoundCue>) {
        self.sounds.extend(cues);
    }

    /// Queues the hurt or death sound of the local player for an `Entity
    /// Status` (2 or 3) addressed to it; other codes are ignored.
    pub fn on_local_player_status(&mut self, status: i8) {
        self.sounds
            .local_player_status(status, self.player.position);
    }

    /// Queues the pop (or, for an experience orb, the chime) of an entity
    /// the server says was picked up, at the entity.
    pub fn on_item_collected(&mut self, orb: bool, pos: glam::DVec3) {
        self.sounds.collect_item(orb, pos);
    }

    /// Queues one wing beat of an ender dragon at `pos`.
    pub fn on_dragon_wings(&mut self, pos: glam::DVec3) {
        self.sounds.dragon_wings(pos);
    }

    /// Queues the cue of a Sound Effect packet.
    pub fn on_sound_effect(
        &mut self,
        packet: &umicraft_protocol::packets::play::clientbound::sound_effect::SoundEffect,
    ) {
        self.sounds.sound_effect(packet);
    }

    /// Queues the cues of an Effect packet (clicks, doors, records, block
    /// breaks).
    pub fn on_effect(
        &mut self,
        packet: &umicraft_protocol::packets::play::clientbound::effect::Effect,
    ) {
        self.sounds.effect(packet);
    }

    /// Applies an authoritative server position and replays the pending
    /// inputs.
    ///
    /// The correction replaces the predicted position. The pending inputs
    /// that the server had not seen yet are replayed on top of it, so the
    /// client ends up where the server would have put it. A correction that
    /// does not match any pending tick is a teleport: the position is taken
    /// over as it is and the pending inputs are dropped.
    pub fn apply_correction<S: BlockSource + ?Sized>(
        &mut self,
        correction: &ServerCorrection,
        world: &S,
    ) {
        let authoritative = correction.position();
        let base = self
            .history
            .find_base(authoritative, BASE_MATCH_TOLERANCE)
            .and_then(|index| self.history.get(index).copied().map(|tick| (index, tick)));

        match base {
            Some((index, state)) => {
                self.player.set_position(authoritative);
                self.player.velocity = state.velocity;
                self.player.on_ground = correction.on_ground;
                self.player.yaw = correction.yaw;
                self.player.pitch = correction.pitch;

                // The matched tick is the one the server confirmed: its
                // position *is* the authoritative one, so its input has
                // already been applied and must not be replayed. The ticks
                // that come after it are the ones the server has not seen
                // yet, and they are replayed on top of the correction.
                let mut replayed = PredictionHistory::new();
                replayed.push(PendingTick {
                    intent: state.intent,
                    position: authoritative,
                    velocity: state.velocity,
                    on_ground: correction.on_ground,
                    yaw: correction.yaw,
                    pitch: correction.pitch,
                });

                let mut previous = authoritative;
                for replay_index in (index + 1)..self.history.len() {
                    let Some(tick) = self.history.get(replay_index).copied() else {
                        break;
                    };
                    previous = self.player.position;
                    self.step_player(&tick.intent, world);
                    replayed.push(PendingTick {
                        intent: tick.intent,
                        position: self.player.position,
                        velocity: self.player.velocity,
                        on_ground: self.player.on_ground,
                        yaw: self.player.yaw,
                        pitch: self.player.pitch,
                    });
                }
                self.previous_position = previous;
                // The replayed ticks replace the old history: the next
                // correction must be able to find a base among them.
                self.history = replayed;
            }
            None => {
                self.player.set_position(authoritative);
                self.player.velocity = DVec3::ZERO;
                self.player.on_ground = correction.on_ground;
                self.player.yaw = correction.yaw;
                self.player.pitch = correction.pitch;
                self.previous_position = authoritative;
                self.history.clear();
            }
        }
    }

    /// Teleports the player to a position of `Player Position and Look`.
    ///
    /// Vanilla sets the position and the rotation and nothing else: the
    /// motion is zeroed on the axes that were absolute and kept on the ones
    /// that were relative (MCP `NetHandlerPlayClient.handlePlayerPosLook`).
    /// The pending inputs are dropped, unlike [`Self::apply_correction`], which
    /// replays them: replaying after a setback put the player ahead of the
    /// server again at once, and an anti-cheat such as GrimAC set the player
    /// back in a loop (observed 2026-11-02).
    pub fn teleport(&mut self, target: &ServerCorrection, relative: [bool; 3]) {
        let position = target.position();
        let keep = |kept: bool, value: f64| if kept { value } else { 0.0 };
        self.player.velocity = DVec3::new(
            keep(relative[0], self.player.velocity.x),
            keep(relative[1], self.player.velocity.y),
            keep(relative[2], self.player.velocity.z),
        );
        self.player.set_position(position);
        self.player.on_ground = target.on_ground;
        self.player.yaw = target.yaw;
        self.player.pitch = target.pitch;
        self.previous_position = position;
        self.history.clear();
    }

    /// The interpolated view of the player for the renderer.
    ///
    /// `alpha` is the fraction of a tick that elapsed since the last tick:
    /// `0.0` is the state of the previous tick, `1.0` the current one.
    #[must_use]
    pub fn interpolated(&self, alpha: f32) -> RenderState {
        let alpha = f64::from(alpha.clamp(0.0, 1.0));
        let feet = self.previous_position.lerp(self.player.position, alpha);
        let eye_height = physics::eye_height(self.player.sneaking);
        // Stays f64: the renderer subtracts its origin before any cast (F2-1a).
        let eye = feet + DVec3::Y * eye_height;
        RenderState {
            position: eye,
            eye,
            orbit_start: Vec3::ZERO,
            // The game keeps degrees (ADR-0076); the renderer radians.
            yaw: self.player.yaw.to_radians(),
            pitch: self.player.pitch.to_radians(),
            on_ground: self.player.on_ground,
            effects: view::ViewEffects::at(&self.player, alpha as f32),
        }
    }

    /// Applies the flight abilities the server announced
    /// (`Player Abilities`, 0x39) and the no-clip flag of the gamemode.
    pub fn set_abilities(&mut self, allow_flying: bool, flying: bool, fly_speed: f32) {
        self.player.allow_flying = allow_flying;
        self.player.flying = flying;
        self.player.fly_speed = fly_speed;
    }

    /// Applies the movement stats of the server state (speed attribute, Jump
    /// Boost, Blindness), the walking speed of the abilities and whether the
    /// food level allows a sprint.
    pub fn set_movement(
        &mut self,
        stats: movement::MovementStats,
        walk_speed: f32,
        well_fed: bool,
    ) {
        self.player.movement_speed = stats.speed;
        self.player.jump_boost = stats.jump_boost;
        self.player.blinded = stats.blinded;
        self.player.walk_speed = walk_speed;
        self.player.well_fed = well_fed;
    }

    /// Sets the world border the player collides with
    /// (`Border::bounds` of the server state).
    pub fn set_border(&mut self, walls: collision::BorderBounds) {
        self.player.border = Some(walls);
    }

    /// Tells how long the bow in use has been drawn (`None` when there is none).
    pub fn set_bow_draw(&mut self, ticks: Option<u32>) {
        self.player.bow_draw_ticks = ticks;
    }

    /// Sets the Depth Strider level of the worn boots.
    pub fn set_depth_strider(&mut self, level: u8) {
        self.player.depth_strider = level;
    }

    /// Replaces the motion of the player (`Entity Velocity`, MCP
    /// `Entity.setVelocity`).
    pub fn set_velocity(&mut self, velocity: DVec3) {
        self.player.velocity = velocity;
    }

    /// Adds to the motion of the player (the push of an `Explosion`).
    pub fn add_velocity(&mut self, velocity: DVec3) {
        self.player.velocity += velocity;
    }

    /// Lets one moving piston block push the player, if the player is in its
    /// box (`TileEntityPiston.launchWithSlimeBlock`). `progress` and
    /// `distance` are the arguments the piston tick hands out, see
    /// [`piston::motion::tick`].
    ///
    /// The previous position is left alone, so the renderer interpolates the
    /// push over the tick.
    pub fn launch_by_piston<S: BlockSource + ?Sized>(
        &mut self,
        world: &S,
        block: &piston::MovingBlock,
        progress: f32,
        distance: f32,
    ) {
        let bounds = self.player.bounding_box();
        if let Some(push) = piston::push::launch(world, block, progress, distance, &bounds) {
            piston::push::apply(&mut self.player, push, world);
        }
    }

    /// Slows the player and stops its sprint after a hit (MCP
    /// `EntityPlayer.attackTargetEntityWithCurrentItem`).
    pub fn reset_sprint(&mut self, reset: combat::SprintReset) {
        self.player.velocity.x *= reset.scale;
        self.player.velocity.z *= reset.scale;
        self.player.set_sprinting(false);
    }

    /// Stands the player at `feet` as it leaves its vehicle
    /// (`Entity.mountEntity(null)`: `setLocationAndAngles` over the vehicle,
    /// the previous position included, so it does not glide there).
    pub fn dismount(&mut self, feet: DVec3) {
        self.player.set_position(feet);
        self.player.velocity = DVec3::ZERO;
        self.previous_position = feet;
        self.history.clear();
    }

    /// Puts the player on the seat of its vehicle instead of simulating it.
    ///
    /// MCP `EntityPlayerSP.onUpdate` calls `Entity.updateRidden` while the
    /// player rides: the motion is cleared and the vehicle sets the position.
    /// The prediction history is dropped, the server never corrects a rider.
    pub fn ride(&mut self, feet: DVec3) {
        self.previous_position = self.player.position;
        self.player.set_position(feet);
        self.player.velocity = DVec3::ZERO;
        self.tick += 1;
        self.history.clear();
    }

    /// Makes the player walk through blocks (spectator mode).
    pub fn set_no_clip(&mut self, no_clip: bool) {
        self.player.no_clip = no_clip;
    }

    /// The kinematic state of the player.
    #[must_use]
    pub fn player(&self) -> &Player {
        &self.player
    }

    /// The feet position of the player on the previous tick.
    #[must_use]
    pub fn previous_position(&self) -> DVec3 {
        self.previous_position
    }

    /// The feet position of the player.
    #[must_use]
    pub fn position(&self) -> DVec3 {
        self.player.position
    }

    /// The number of ticks that were simulated.
    #[must_use]
    pub fn tick_count(&self) -> u64 {
        self.tick
    }

    /// The pending-input history.
    #[must_use]
    pub fn history(&self) -> &PredictionHistory {
        &self.history
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use umicraft_world::BlockState;

    /// A block source backed by a hash map, for tests.
    #[derive(Debug, Default)]
    struct TestBlocks {
        blocks: HashMap<(i32, i32, i32), BlockState>,
    }

    impl TestBlocks {
        fn flat() -> Self {
            let mut blocks = Vec::new();
            for x in -16..16 {
                for z in -16..16 {
                    blocks.push((x, 0, z, BlockState::new(1, 0)));
                }
            }
            Self::with(&blocks)
        }

        fn with(blocks: &[(i32, i32, i32, BlockState)]) -> Self {
            let mut source = Self::default();
            for (x, y, z, state) in blocks {
                source.blocks.insert((*x, *y, *z), *state);
            }
            source
        }
    }

    impl BlockSource for TestBlocks {
        fn block(&self, x: i32, y: i32, z: i32) -> BlockState {
            self.blocks
                .get(&(x, y, z))
                .copied()
                .unwrap_or(BlockState::AIR)
        }
    }

    #[test]
    fn a_rider_is_put_on_the_seat_and_its_motion_is_cleared() {
        let mut state = GameState::new(DVec3::new(0.0, 5.0, 0.0));
        state.set_velocity(DVec3::new(0.3, 0.2, 0.1));
        state.ride(DVec3::new(4.0, 6.0, 4.0));
        assert_eq!(state.position(), DVec3::new(4.0, 6.0, 4.0));
        assert_eq!(state.previous_position(), DVec3::new(0.0, 5.0, 0.0));
        assert_eq!(state.player().velocity, DVec3::ZERO);
    }

    #[test]
    fn the_simulation_is_deterministic() {
        let world = TestBlocks::flat();
        let intents: Vec<InputIntent> = (0..30)
            .map(|tick| {
                let mut intent = InputIntent::walking(0.0);
                intent.jump = tick % 7 == 0;
                intent
            })
            .collect();

        let run = |world: &TestBlocks| {
            let mut state = GameState::new(DVec3::new(0.0, 1.0, 0.0));
            for intent in &intents {
                state.tick(intent, world);
            }
            state.position()
        };

        assert_eq!(run(&world), run(&world));
    }

    #[test]
    fn the_trajectory_of_a_walk_is_the_analytic_one() {
        // The player walks on a flat stone floor from z = 0 towards +Z (yaw 0).
        //
        // On the ground the friction is the slipperiness of stone times 0.91,
        // `f = 0.6 * 0.91` (MCP `EntityLivingBase.java:1599-1604`); the
        // movement factor is `0.16277136 / f^3` (line 1606), the movement
        // speed attribute 0.1 (`EntityPlayer.java:193`) and the input is
        // damped by 0.98 (line 2020). Every tick adds the acceleration to
        // the motion, moves by it, then damps it by `f` (line 1670).
        //
        // The first two ticks are still in the air: the player starts with
        // `onGround == false` and only lands once the gravity has pulled it
        // onto the floor, so those ticks use the air control factor of 0.02
        // (`EntityLivingBase.java:1615`) and the air friction of 0.91.
        let world = TestBlocks::flat();
        let mut state = GameState::new(DVec3::new(0.0, 1.0, 0.0));
        let intent = InputIntent::walking(0.0);

        for _ in 0..20 {
            state.tick(&intent, &world);
        }

        // The vanilla arithmetic: `float` accelerations and frictions, widened
        // when they meet the `double` motion (ADR-0076).
        let ground = 0.6_f32 * physics::GROUND_FRICTION;
        let walk = physics::WALK_SPEED as f32 * (0.162_771_36_f32 / (ground * ground * ground));
        let mut motion = 0.0_f64;
        let mut expected = 0.0;
        for tick in 0..20 {
            let (acceleration, friction) = if tick < 2 {
                (0.98_f32 * 0.02, physics::GROUND_FRICTION)
            } else {
                (0.98_f32 * walk, ground)
            };
            motion += f64::from(acceleration);
            let friction = f64::from(friction);
            expected += motion;
            motion *= friction;
        }
        assert!(
            (state.position().z - expected).abs() < 1e-12,
            "expected {expected}, got {}",
            state.position().z
        );
    }

    /// Regression test (GrimAC setbacks, 2026-11-02): a teleport to a position
    /// the player has been at is taken as it is, nothing is replayed on top.
    #[test]
    fn a_teleport_does_not_replay_the_pending_inputs() {
        let world = TestBlocks::flat();
        let mut state = GameState::new(DVec3::new(0.0, 1.0, 0.0));
        let intent = InputIntent::walking(0.0);
        let mut visited = Vec::new();
        for _ in 0..10 {
            state.tick(&intent, &world);
            visited.push(state.position());
        }
        let back = visited[4];
        let target = ServerCorrection::new(back.x, back.y, back.z, 0.0, 0.0, true);
        state.teleport(&target, [false; 3]);
        assert_eq!(state.position(), back);
        assert_eq!(state.player().velocity, DVec3::ZERO);
        state.tick(&InputIntent::still(0.0), &world);
        assert!((state.position() - back).length() < 0.1);
    }

    #[test]
    fn a_teleport_keeps_the_motion_of_the_relative_axes() {
        let world = TestBlocks::flat();
        let mut state = GameState::new(DVec3::new(0.0, 1.0, 0.0));
        for _ in 0..5 {
            state.tick(&InputIntent::walking(0.0), &world);
        }
        let moving = state.player().velocity;
        assert!(moving.z != 0.0);
        let target = ServerCorrection::new(0.0, 1.0, 0.0, 0.0, 0.0, true);
        state.teleport(&target, [false, false, true]);
        assert_eq!(state.player().velocity.z, moving.z);
        assert_eq!(state.player().velocity.x, 0.0);
    }

    #[test]
    fn a_correction_converges_back_to_the_authoritative_position() {
        let world = TestBlocks::flat();
        let mut state = GameState::new(DVec3::new(0.0, 1.0, 0.0));
        let intent = InputIntent::walking(0.0);
        for _ in 0..10 {
            state.tick(&intent, &world);
        }
        let predicted = state.position();

        // The server was three ticks behind and disagrees by a little.
        let authoritative = DVec3::new(predicted.x, predicted.y, predicted.z - 0.5);
        let correction = ServerCorrection::new(
            authoritative.x,
            authoritative.y,
            authoritative.z,
            0.0,
            0.0,
            true,
        );
        state.apply_correction(&correction, &world);

        // The client is now anchored at the authoritative position and the
        // pending inputs were replayed on top of it, so the remaining error
        // is the distance the server did not know about yet.
        let error = (state.position() - authoritative).length();
        assert!(
            error < 1.0,
            "the client must stay close to the server, got {error}"
        );
        assert!(
            (state.position().z - authoritative.z) > 0.0,
            "the pending inputs must have been replayed"
        );
    }

    #[test]
    fn a_correction_replays_the_pending_ticks_without_replaying_the_base() {
        // Regression: the matched tick is the one the server confirmed, so
        // its input has already been applied. Replaying it as well moved the
        // player one tick too far.
        let world = TestBlocks::flat();
        let mut state = GameState::new(DVec3::new(0.0, 1.0, 0.0));
        let intent = InputIntent::walking(0.0);
        for _ in 0..10 {
            state.tick(&intent, &world);
        }
        let predicted = state.position();

        // The server confirms the position of the fifth tick.
        let base = state.history().get(5).expect("a recorded tick").position;
        let correction = ServerCorrection::new(base.x, base.y, base.z, 0.0, 0.0, true);
        state.apply_correction(&correction, &world);

        // The five ticks that follow the confirmed one are replayed, so the
        // player ends up where the prediction had put it, not one tick
        // further.
        let expected = predicted.z;
        assert!(
            (state.position().z - expected).abs() < 1e-12,
            "expected {expected}, got {}",
            state.position().z
        );
    }

    #[test]
    fn a_correction_keeps_the_replayed_ticks_for_the_next_correction() {
        // Regression: the history used to be cleared right after the
        // replay, so the next correction could not find a base any more.
        let world = TestBlocks::flat();
        let mut state = GameState::new(DVec3::new(0.0, 1.0, 0.0));
        let intent = InputIntent::walking(0.0);
        for _ in 0..10 {
            state.tick(&intent, &world);
        }
        let base = state.history().get(5).expect("a recorded tick").position;
        let correction = ServerCorrection::new(base.x, base.y, base.z, 0.0, 0.0, true);
        state.apply_correction(&correction, &world);

        assert!(
            state.history().len() >= 5,
            "the replayed ticks must stay in the history, got {}",
            state.history().len()
        );
        // A second correction on the same base lands on the same place: the
        // replay is deterministic and the base is still in the history.
        let after_first = state.position();
        state.apply_correction(&correction, &world);
        assert!(
            (state.position().z - after_first.z).abs() < 1e-12,
            "the second correction must not drift, got {} instead of {}",
            state.position().z,
            after_first.z
        );
        assert!(
            state.position().z > base.z,
            "the pending ticks must have been replayed again"
        );
    }

    #[test]
    fn a_teleport_moves_the_player_without_replaying() {
        let world = TestBlocks::flat();
        let mut state = GameState::new(DVec3::new(0.0, 1.0, 0.0));
        for _ in 0..10 {
            state.tick(&InputIntent::walking(0.0), &world);
        }
        let correction = ServerCorrection::new(100.0, 70.0, 100.0, 1.0, 0.0, true);
        state.apply_correction(&correction, &world);
        assert_eq!(state.position(), DVec3::new(100.0, 70.0, 100.0));
        assert!(state.history().is_empty());
    }

    #[test]
    fn the_render_state_is_interpolated() {
        let world = TestBlocks::flat();
        let mut state = GameState::new(DVec3::new(0.0, 1.0, 0.0));
        state.tick(&InputIntent::walking(0.0), &world);
        let previous = state.interpolated(0.0).position;
        let current = state.interpolated(1.0).position;
        let middle = state.interpolated(0.5).position;
        assert!((middle.z - (previous.z + current.z) / 2.0).abs() < 1e-5);
        // The eye sits 1.62 above the feet.
        assert!((current.y - (1.0 + physics::EYE_HEIGHT)).abs() < 1e-9);
    }

    /// A few hundred ticks of walking, sprint-jumping and turning.
    fn mixed_intents() -> Vec<InputIntent> {
        (0..300_u16)
            .map(|tick| {
                input::RawInput {
                    forward: if tick % 50 < 40 { 1.0 } else { 0.0 },
                    strafe: if tick % 7 == 3 { 1.0 } else { 0.0 },
                    jump: tick % 11 < 3,
                    sprint: tick % 100 > 20,
                    yaw: f32::from(tick) * 2.5,
                    ..input::RawInput::default()
                }
                .to_intent()
            })
            .collect()
    }

    fn run_trajectory(
        physics: Option<Box<dyn PhysicsOverride>>,
        world: &TestBlocks,
    ) -> Vec<(DVec3, DVec3)> {
        let mut state = GameState::new(DVec3::new(0.5, 1.0, 0.5));
        state.set_physics(physics);
        mixed_intents()
            .iter()
            .map(|intent| {
                state.tick(intent, world);
                (state.position(), state.player().velocity)
            })
            .collect()
    }

    /// Calls the vanilla step once and counts its own calls.
    #[derive(Default)]
    struct Identity {
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl PhysicsOverride for Identity {
        fn step(
            &mut self,
            player: &mut Player,
            _intent: &InputIntent,
            vanilla: &mut dyn FnMut(&mut Player),
        ) {
            self.calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            vanilla(player);
        }
    }

    struct Frozen;

    impl PhysicsOverride for Frozen {
        fn step(&mut self, _: &mut Player, _: &InputIntent, _: &mut dyn FnMut(&mut Player)) {}
    }

    struct Scaled;

    impl PhysicsOverride for Scaled {
        fn step(
            &mut self,
            player: &mut Player,
            _: &InputIntent,
            vanilla: &mut dyn FnMut(&mut Player),
        ) {
            vanilla(player);
            player.velocity.x *= 0.5;
            player.velocity.z *= 0.5;
        }
    }

    #[test]
    fn an_identity_override_is_bit_identical_to_none() {
        let world = TestBlocks::flat();
        let plain = run_trajectory(None, &world);
        let wrapped = run_trajectory(Some(Box::new(Identity::default())), &world);
        assert_eq!(plain, wrapped);
    }

    #[test]
    fn an_override_that_skips_vanilla_freezes_the_player() {
        let world = TestBlocks::flat();
        let trajectory = run_trajectory(Some(Box::new(Frozen)), &world);
        assert!(trajectory
            .iter()
            .all(|(position, _)| *position == DVec3::new(0.5, 1.0, 0.5)));
    }

    #[test]
    fn an_override_that_scales_velocity_changes_the_trajectory() {
        let world = TestBlocks::flat();
        assert_ne!(
            run_trajectory(None, &world),
            run_trajectory(Some(Box::new(Scaled)), &world)
        );
    }

    #[test]
    fn the_replay_of_a_correction_uses_the_override() {
        let world = TestBlocks::flat();
        let identity = Identity::default();
        let calls = identity.calls.clone();
        let mut state = GameState::new(DVec3::new(0.0, 1.0, 0.0));
        state.set_physics(Some(Box::new(identity)));
        let intent = InputIntent::walking(0.0);
        for _ in 0..10 {
            state.tick(&intent, &world);
        }
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 10);

        let base = state.history().get(5).expect("a recorded tick").position;
        let correction = ServerCorrection::new(base.x, base.y, base.z, 0.0, 0.0, true);
        state.apply_correction(&correction, &world);
        // The four ticks after the confirmed one are replayed.
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 10 + 4);
    }
}

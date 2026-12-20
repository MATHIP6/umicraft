// SPDX-License-Identifier: MIT OR Apache-2.0

//! The 1.8 movement rules.
//!
//! Every constant of this module is taken from the MCP reference and cited
//! in `docs/sources.md`. The step itself follows MCP
//! `net/minecraft/entity/EntityLivingBase.java`:
//!
//! 1. the sprint state machine of `EntityPlayerSP.onLivingUpdate` (line 782),
//! 2. the drop of tiny motions (line 1963),
//! 3. the jump (line 1997),
//! 4. the travel step (line 2020) that calls
//!    `moveEntityWithHeading` (line 1591) and `moveEntity` (line 1646).
//!
//! The step is deterministic: it reads no clock and uses no randomness, so
//! the same [`InputIntent`] sequence against the same world always produces
//! the same trajectory.

use glam::DVec3;

use crate::collision::{self, BorderBounds, Bordered, MoveOptions};
use crate::input::{InputIntent, SPRINT_FORWARD_THRESHOLD};
use crate::media;
use crate::mth;
use crate::shapes::{is_normal_cube, Aabb, BlockSource};
use crate::sound::step::StepFacts;
use crate::view;
use umicraft_world::BlockState;

/// The width of the player bounding box (MCP `EntityPlayer.java`:
/// `setSize(0.6F, 1.8F)`; `Entity.width` is a `float`).
pub const PLAYER_WIDTH: f64 = 0.6_f32 as f64;

/// The height of the player bounding box (`setSize(0.6F, 1.8F)`).
pub const PLAYER_HEIGHT: f64 = 1.8_f32 as f64;

/// Half the width of the player bounding box: `Entity.setPosition` computes
/// `width / 2.0F` in `float` (MCP `Entity.java:365`).
pub const PLAYER_HALF_WIDTH: f64 = (0.6_f32 / 2.0) as f64;

/// The height of the player's eyes (MCP `EntityPlayer.getEyeHeight`, `1.62F`).
pub const EYE_HEIGHT: f64 = 1.62_f32 as f64;

/// How much lower the eyes are while sneaking (MCP `EntityPlayer.getEyeHeight`,
/// `f -= 0.08F`, in `float`).
pub const SNEAKING_EYE_HEIGHT_OFFSET: f32 = 0.08;

/// The height of the eyes above the feet (MCP `EntityPlayer.getEyeHeight`):
/// the subtraction is a `float` one, widened afterwards.
#[must_use]
pub fn eye_height(sneaking: bool) -> f64 {
    if sneaking {
        f64::from(1.62_f32 - SNEAKING_EYE_HEIGHT_OFFSET)
    } else {
        EYE_HEIGHT
    }
}

/// The base value of the movement speed attribute of a player
/// (MCP `EntityPlayer.java:193`: `0.10000000149011612D`, the `float` 0.1).
pub const WALK_SPEED: f64 = 0.100_000_001_490_116_12;

/// The sprinting bonus of the movement speed attribute
/// (MCP `EntityLivingBase.java:57`: `0.30000001192092896D` with operation
/// `2`, multiply total).
pub const SPRINT_SPEED_BONUS: f64 = 0.300_000_011_920_928_96;

/// The default walking speed of the abilities
/// (MCP `PlayerCapabilities.walkSpeed`, line 26).
pub const DEFAULT_WALK_SPEED: f32 = 0.1;

/// The upwards motion a Jump Boost level adds (MCP `EntityLivingBase.java:1562`,
/// `0.1F`, multiplied in `float`).
const JUMP_BOOST_PER_LEVEL: f32 = 0.1;

/// The food level above which the player may sprint
/// (MCP `EntityPlayerSP.java:799`: `foodLevel > 6`).
pub const SPRINT_FOOD_LIMIT: f32 = 6.0;

/// The default flying speed (MCP `PlayerCapabilities.flySpeed`, line 25).
pub const DEFAULT_FLY_SPEED: f32 = 0.05;

/// The ticks in which a second jump press toggles flight
/// (MCP `EntityPlayerSP.java:834`).
pub const FLY_TOGGLE_TICKS: u32 = 7;

/// The vertical flying acceleration per unit of flying speed
/// (MCP `EntityPlayerSP.java:852,857`: `getFlySpeed() * 3.0F`, in `float`).
const FLY_VERTICAL_FACTOR: f32 = 3.0;

/// The part of the vertical motion a flying player keeps each tick
/// (MCP `EntityPlayer.java:1800`).
const FLY_VERTICAL_KEEP: f64 = 0.6;

/// The upwards motion of a jump (MCP `EntityLivingBase.java:1561`, `0.42F`).
pub const JUMP_MOTION: f32 = 0.42;

/// The forward boost of a sprinting jump (MCP `EntityLivingBase.java:1568`,
/// `MathHelper.sin(f) * 0.2F`, in `float`).
pub const SPRINT_JUMP_BOOST: f32 = 0.2;

/// The friction applied to the horizontal motion in the air; on the ground it
/// is multiplied by the slipperiness of the block below
/// (MCP `EntityLivingBase.java:1599-1604`, `0.91F`, in `float`).
pub const GROUND_FRICTION: f32 = 0.91;

/// The slipperiness of an ordinary block (MCP `Block.java:289`, `0.6F`).
pub const DEFAULT_SLIPPERINESS: f32 = 0.6;

/// The horizontal motion the push out of a block sets
/// (MCP `EntityPlayerSP.java:480`: `float f = 0.1F`, widened).
pub const PUSH_OUT_SPEED: f64 = 0.100_000_001_490_116_12;

/// The horizontal speed limit on a ladder
/// (MCP `EntityLivingBase.java:1627`, `0.15F` widened).
pub const LADDER_SPEED: f64 = 0.15000000596046448;

/// The downward speed limit on a ladder (MCP `EntityLivingBase.java:1632`,
/// `-0.15D`: a `double`, unlike the horizontal limit).
const LADDER_FALL_SPEED: f64 = 0.15;

/// The vertical motion of a player that walks into the wall on a ladder
/// (MCP `EntityLivingBase.java:1649`).
pub const LADDER_CLIMB: f64 = 0.2;

/// What the jump key adds to the vertical motion in water or lava
/// (MCP `EntityLivingBase.java:1580`, `0.03999999910593033D`).
pub const LIQUID_SWIM_UP: f64 = 0.039_999_999_105_930_33;

/// The gravity in a liquid (MCP `EntityLivingBase.java:1711`).
pub const LIQUID_GRAVITY: f64 = 0.02;

/// The friction of the water, the value Depth Strider moves away from
/// (MCP `EntityLivingBase.java:1691`, `0.8F`).
const WATER_FRICTION: f32 = 0.8;

/// The water acceleration (MCP `EntityLivingBase.java:1692`, `0.02F`).
const LIQUID_ACCELERATION: f32 = 0.02;

/// The land friction Depth Strider 3 reaches in the water
/// (MCP `EntityLivingBase.java:1699`, `0.54600006F`).
const DEPTH_STRIDER_FRICTION: f32 = 0.546_000_06;

/// The highest Depth Strider level that counts
/// (MCP `EntityLivingBase.java:1694`).
const DEPTH_STRIDER_MAX: u8 = 3;

/// The height above the start of the tick a swimmer must be able to reach
/// to climb out (MCP `EntityLivingBase.java:1712`, `0.6000000238418579D`).
const CLIMB_OUT_HEIGHT: f64 = 0.600_000_023_841_857_9;

/// The vertical motion of a swimmer that climbs out
/// (MCP `EntityLivingBase.java:1714`, `0.30000001192092896D`).
const CLIMB_OUT_MOTION: f64 = 0.300_000_011_920_928_96;

/// The vertical factor of a move through a cobweb
/// (MCP `Entity.java:605`, `0.05000000074505806D`).
const WEB_VERTICAL_FACTOR: f64 = 0.05000000074505806;

/// The slime block id, the one block that bounces a landing entity.
const SLIME_BLOCK: u16 = 165;

/// How far below the feet a move reads the block it ends on
/// (MCP `Entity.moveEntity`: `0.20000000298023224D`).
const STOOD_ON_DEPTH: f64 = 0.200_000_002_980_232_24;

/// The vertical speed above which a slime block does not slow the walk
/// (MCP `BlockSlime.java:61`).
const SLIME_WALK_LIMIT: f64 = 0.1;

/// The part of the horizontal motion a slime block keeps when still
/// (MCP `BlockSlime.java:63`).
const SLIME_WALK_FACTOR: f64 = 0.4;

/// What the vertical speed adds back to [`SLIME_WALK_FACTOR`]
/// (MCP `BlockSlime.java:63`).
const SLIME_WALK_BOUNCE_SHARE: f64 = 0.2;

/// The numerator of the movement speed factor (MCP `EntityLivingBase.java:1606`,
/// `0.16277136F`, divided in `float`).
pub const MOVE_SPEED_NUMERATOR: f32 = 0.162_771_36;

/// The damping applied to the latched input before it is used
/// (MCP `EntityLivingBase.java:2031-2032`, `0.98F`, in `float`).
pub const INPUT_DAMPING: f32 = 0.98;

/// The acceleration factor of a player in the air
/// (MCP `EntityPlayer.java:164`, `speedInAir = 0.02F`).
pub const AIR_CONTROL: f32 = 0.02;

/// The share of [`AIR_CONTROL`] a sprint adds, in `double`
/// (MCP `EntityPlayer.java:631`).
const SPRINT_AIR_CONTROL_BONUS: f64 = 0.3;

/// The gravity applied every tick (MCP `EntityLivingBase.java:1666`).
pub const GRAVITY: f64 = 0.08;

/// The vertical motion over a missing chunk column, before the damping
/// (MCP `EntityLivingBase.java:1668`: `motionY = -0.1D`).
const UNLOADED_SINK_SPEED: f64 = 0.1;

/// The damping applied to the vertical motion
/// (MCP `EntityLivingBase.java:1669`, `0.9800000190734863D`: the `float`
/// 0.98 written out).
pub const VERTICAL_DAMPING: f64 = 0.980_000_019_073_486_3;

/// The height of a ledge a player can step up (MCP `EntityLivingBase.java:208`).
///
/// The value is the **client** player's (0.6). The server player sets its
/// step height to 0 (MCP `EntityPlayerMP.java:193`), which looks like a
/// disagreement but is not one:
///
/// * the client reports the position it *reached*, vertical rise included;
/// * the server resolves the axes in the order Y, X, Z
///   (MCP `Entity.java:691`, `:699`, `:706`), so the rise is applied first
///   and the horizontal move is no longer blocked by the ledge.
///
/// The two therefore end up at the same place, and the client must keep the
/// 0.6 to be able to walk up a slab at all. It is the `float` 0.6F widened
/// (`0.6000000238418579`): a ledge exactly 0.6F high, such as a boat, can be
/// stepped onto.
pub const STEP_HEIGHT: f64 = 0.6_f32 as f64;

/// Motions smaller than this are dropped (MCP `EntityLivingBase.java:1963`).
pub const MOTION_EPSILON: f64 = 0.005;

/// The number of ticks between two jumps (MCP `EntityLivingBase.java:2010`).
pub const JUMP_COOLDOWN_TICKS: u32 = 10;

/// The number of ticks the double-tap sprint window lasts
/// (MCP `EntityPlayerSP.java:805`).
pub const SPRINT_TOGGLE_TICKS: u32 = 7;

/// The number of ticks a sprint lasts after it was enabled
/// (MCP `EntityPlayerSP.java:519`).
pub const SPRINT_DURATION_TICKS: u32 = 600;

/// The kinematic state of the local player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Player {
    /// The feet position: the centre of the bounding box on X and Z and its
    /// bottom on Y (MCP `Entity.posX/posY/posZ`). Read it freely; change it
    /// only with [`Player::set_position`], which keeps
    /// [`Player::bounds`] in step.
    pub position: DVec3,
    /// The bounding box, the truth the moves work on: like vanilla
    /// (`Entity.moveEntity` then `resetPositionToBB`), a move offsets the box
    /// and the position is read back from it, so it carries the same rounding
    /// as vanilla's `posX = (minX + maxX) / 2`.
    pub bounds: Aabb,
    /// The motion vector (MCP `Entity.motionX/motionY/motionZ`).
    pub velocity: DVec3,
    /// The horizontal view angle in degrees, never wrapped
    /// (MCP `Entity.rotationYaw`; ADR-0076).
    pub yaw: f32,
    /// The vertical view angle in degrees, positive looking down
    /// (MCP `Entity.rotationPitch`).
    pub pitch: f32,
    /// Whether the player rests on the ground.
    pub on_ground: bool,
    /// How far the player has fallen since it left the ground (MCP
    /// `Entity.fallDistance`); it makes a hit a critical one.
    pub fall_distance: f32,
    /// Whether the player is sprinting.
    pub sprinting: bool,
    /// Whether the movement speed attribute holds the sprint modifier.
    ///
    /// MCP `EntityLivingBase.setSprinting` removes the modifier and adds it
    /// back when the sprint starts, and `NetHandlerPlayClient
    /// .handleEntityProperties` replaces every modifier of the attribute
    /// with the server's list, the sprint one included (MC-69459). The
    /// movement reads this flag, not [`Player::sprinting`].
    pub sprint_modifier: bool,
    /// Whether the player is sneaking.
    pub sneaking: bool,
    /// The ticks an enabled sprint still lasts
    /// (MCP `EntityPlayerSP.sprintingTicksLeft`, line 114).
    pub sprinting_ticks_left: u32,
    /// The ticks the double-tap sprint window still lasts
    /// (MCP `EntityPlayerSP.sprintToggleTimer`, line 111).
    pub sprint_toggle_timer: u32,
    /// The ticks before the player may jump again
    /// (MCP `EntityLivingBase.jumpTicks`, line 186).
    pub jump_ticks: u32,
    /// The movement speed attribute without the sprint boost
    /// (MCP `generic.movementSpeed`): the walk speed plus the effects and
    /// modifiers of the server. See [`crate::movement`].
    pub movement_speed: f64,
    /// The walking speed of the abilities (MCP `PlayerCapabilities.walkSpeed`),
    /// the reference of the FOV modifier.
    pub walk_speed: f32,
    /// The level of the Jump Boost effect, `0` without it
    /// (`amplifier + 1`).
    pub jump_boost: u8,
    /// Whether the food level lets the player sprint (above 6 points).
    pub well_fed: bool,
    /// Whether the Blindness effect stops a sprint from starting.
    pub blinded: bool,
    /// The sprint multiplier in effect for the current tick.
    ///
    /// The vanilla code refreshes the movement speed attribute *after* the
    /// movement (MCP `EntityPlayer.java:627-634`), so the sprint state of the
    /// previous tick decides the speed of the current one.
    pub speed_multiplier: f64,
    /// The acceleration in the air (MCP `EntityLivingBase.jumpMovementFactor`).
    ///
    /// `EntityPlayer.java:627-631` sets it *after* the movement, so like
    /// [`Player::speed_multiplier`] it carries the sprint of the previous
    /// tick.
    pub jump_movement_factor: f32,
    /// How many ticks the bow in use has been drawn, `None` when no bow is
    /// drawn; it narrows the field of view.
    pub bow_draw_ticks: Option<u32>,
    /// The forward input of the previous tick, used by the double-tap sprint.
    pub previous_forward: f32,
    /// Whether the last move was blocked horizontally.
    pub collided_horizontally: bool,
    /// The world border, `None` when the game has not set one (tests).
    pub border: Option<BorderBounds>,
    /// Whether the player was last found outside the border (MCP
    /// `Entity.isOutsideBorder`): it widens or narrows the border test by a
    /// block so a player outside is not walled in.
    pub outside_border: bool,
    /// Whether the last move touched a cobweb, which slows the next one
    /// (MCP `Entity.isInWeb`).
    pub in_web: bool,
    /// Whether the player is in water this tick (MCP `Entity.inWater`, set by
    /// `handleWaterMovement` at the start of the tick).
    pub in_water: bool,
    /// The Depth Strider level of the boots, 0 without the enchantment
    /// (MCP `EnchantmentHelper.getDepthStriderModifier`); the client sets it
    /// from the worn boots.
    pub depth_strider: u8,
    /// Whether the player may toggle flight
    /// (MCP `PlayerCapabilities.allowFlying`).
    pub allow_flying: bool,
    /// Whether the player is flying (MCP `PlayerCapabilities.isFlying`).
    pub flying: bool,
    /// The flying speed (MCP `PlayerCapabilities.flySpeed`).
    pub fly_speed: f32,
    /// Whether the player moves through blocks (MCP `Entity.noClip`).
    pub no_clip: bool,
    /// Whether the jump key was held on the previous tick, for the
    /// double-tap flight toggle.
    pub previous_jump: bool,
    /// The ticks the double-tap flight window still lasts
    /// (MCP `EntityPlayerSP.flyToggleTimer`, line 112).
    pub fly_toggle_timer: u32,
    /// The distance walked, scaled for the view bobbing
    /// (MCP `Entity.distanceWalkedModified`: 0.6 per block).
    pub walk_distance: f32,
    /// [`Player::walk_distance`] of the previous tick.
    pub prev_walk_distance: f32,
    /// The smoothed horizontal speed that drives the sway
    /// (MCP `EntityPlayer.cameraYaw`).
    pub camera_sway: f32,
    /// [`Player::camera_sway`] of the previous tick.
    pub prev_camera_sway: f32,
    /// The smoothed vertical-speed tilt in degrees
    /// (MCP `EntityPlayer.cameraPitch`).
    pub camera_tilt: f32,
    /// [`Player::camera_tilt`] of the previous tick.
    pub prev_camera_tilt: f32,
    /// The smoothed field-of-view modifier
    /// (MCP `EntityRenderer.fovModifierHand`).
    pub fov_modifier: f32,
    /// [`Player::fov_modifier`] of the previous tick.
    pub prev_fov_modifier: f32,
    /// What the last [`step`] did that the footsteps depend on; see
    /// [`crate::sound::step`].
    pub step_facts: StepFacts,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            position: DVec3::ZERO,
            bounds: bounds_at(DVec3::ZERO),
            velocity: DVec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            on_ground: false,
            fall_distance: 0.0,
            sprinting: false,
            sprint_modifier: false,
            sneaking: false,
            sprinting_ticks_left: 0,
            sprint_toggle_timer: 0,
            jump_ticks: 0,
            movement_speed: WALK_SPEED,
            walk_speed: DEFAULT_WALK_SPEED,
            jump_boost: 0,
            well_fed: true,
            blinded: false,
            speed_multiplier: 1.0,
            jump_movement_factor: AIR_CONTROL,
            bow_draw_ticks: None,
            previous_forward: 0.0,
            collided_horizontally: false,
            border: None,
            outside_border: false,
            in_web: false,
            in_water: false,
            depth_strider: 0,
            allow_flying: false,
            flying: false,
            fly_speed: DEFAULT_FLY_SPEED,
            no_clip: false,
            previous_jump: false,
            fly_toggle_timer: 0,
            walk_distance: 0.0,
            prev_walk_distance: 0.0,
            camera_sway: 0.0,
            prev_camera_sway: 0.0,
            camera_tilt: 0.0,
            prev_camera_tilt: 0.0,
            fov_modifier: 1.0,
            prev_fov_modifier: 1.0,
            step_facts: StepFacts::default(),
        }
    }
}

impl Player {
    /// Creates a player at the given feet position.
    #[must_use]
    pub fn new(position: DVec3) -> Self {
        let mut player = Self::default();
        player.set_position(position);
        player
    }

    /// The bounding box of the player ([`Player::bounds`]).
    #[must_use]
    pub fn bounding_box(&self) -> Aabb {
        self.bounds
    }

    /// Places the feet at `position` and rebuilds the box around them
    /// (MCP `Entity.setPosition`, line 365).
    pub fn set_position(&mut self, position: DVec3) {
        self.position = position;
        self.bounds = bounds_at(position);
    }

    /// Moves the box by `delta` and reads the position back from it
    /// (MCP `Entity.moveEntity` then `resetPositionToBB`).
    pub fn move_bounds(&mut self, delta: DVec3) {
        self.set_bounds(self.bounds.offset(delta));
    }

    /// Takes `bounds` as the new box and reads the position back from it
    /// (MCP `Entity.resetPositionToBB`).
    pub fn set_bounds(&mut self, bounds: Aabb) {
        self.bounds = bounds;
        self.position = DVec3::new(
            (bounds.min.x + bounds.max.x) / 2.0,
            bounds.min.y,
            (bounds.min.z + bounds.max.z) / 2.0,
        );
    }

    /// The position of the player's eyes.
    #[must_use]
    pub fn eye_position(&self) -> DVec3 {
        self.position + DVec3::Y * eye_height(self.sneaking)
    }

    /// Enables or disables the sprint.
    ///
    /// MCP `EntityPlayerSP.setSprinting` (line 516) restarts the sprint timer
    /// when the sprint is enabled and clears it when it is disabled.
    pub fn set_sprinting(&mut self, sprinting: bool) {
        self.sprinting = sprinting;
        self.sprint_modifier = sprinting;
        self.sprinting_ticks_left = if sprinting { SPRINT_DURATION_TICKS } else { 0 };
    }
}

/// The box `Entity.setPosition` builds around the feet:
/// `(x - w/2, y, z - w/2) .. (x + w/2, y + h, z + w/2)`.
fn bounds_at(position: DVec3) -> Aabb {
    Aabb::new(
        DVec3::new(
            position.x - PLAYER_HALF_WIDTH,
            position.y,
            position.z - PLAYER_HALF_WIDTH,
        ),
        DVec3::new(
            position.x + PLAYER_HALF_WIDTH,
            position.y + PLAYER_HEIGHT,
            position.z + PLAYER_HALF_WIDTH,
        ),
    )
}

/// Advances the player by exactly one tick.
///
/// The function is pure with respect to the world: it only reads blocks, and
/// the same intent sequence always produces the same trajectory.
///
/// The step allocates nothing: the player state is a plain `Copy` struct and
/// the collision solver only ever holds a few boxes on the stack (see
/// [`crate::collision`]).
pub fn step<S: BlockSource + ?Sized>(player: &mut Player, intent: &InputIntent, world: &S) {
    player.yaw = intent.yaw;
    player.pitch = intent.pitch;
    // The sprint double tap reads the sneak key of the previous tick.
    let was_sneaking = player.sneaking;
    player.sneaking = intent.sneak;
    player.step_facts = StepFacts::default();
    player.prev_walk_distance = player.walk_distance;
    player.prev_camera_sway = player.camera_sway;
    player.prev_camera_tilt = player.camera_tilt;

    // The water check and the current, MCP `Entity.onEntityUpdate`, which
    // runs before the living update, for a spectator too.
    update_water_state(player, world);

    update_sprint(player, intent, was_sneaking);

    update_flight(player, intent);

    // MCP `EntityPlayerSP.java:795-798`, before the living update; the
    // override of `pushOutOfBlocks` returns early for a no-clip player.
    if !player.no_clip {
        push_out_of_blocks(player, world);
    }

    // Drop the tiny motions, MCP `EntityLivingBase.java:1963-1976`.
    if player.velocity.x.abs() < MOTION_EPSILON {
        player.velocity.x = 0.0;
    }
    if player.velocity.y.abs() < MOTION_EPSILON {
        player.velocity.y = 0.0;
    }
    if player.velocity.z.abs() < MOTION_EPSILON {
        player.velocity.z = 0.0;
    }

    // The jump, MCP `EntityLivingBase.java:1997-2016`.
    if player.jump_ticks > 0 {
        player.jump_ticks -= 1;
    }
    if intent.jump {
        // In a liquid the jump key swims up instead, MCP
        // `EntityLivingBase.updateAITick` and `handleJumpLava` (line 1578).
        if player.in_water || media::is_in_lava(player, world) {
            player.velocity.y += LIQUID_SWIM_UP;
        } else if player.on_ground && player.jump_ticks == 0 {
            // MCP `EntityLivingBase.jump`: every product is a `float`
            // widened on the addition.
            player.velocity.y = f64::from(JUMP_MOTION);
            if player.jump_boost > 0 {
                player.velocity.y += f64::from(f32::from(player.jump_boost) * JUMP_BOOST_PER_LEVEL);
            }
            if player.sprinting {
                let angle = player.yaw * mth::DEG_TO_RAD;
                player.velocity.x -= f64::from(mth::sin(angle) * SPRINT_JUMP_BOOST);
                player.velocity.z += f64::from(mth::cos(angle) * SPRINT_JUMP_BOOST);
            }
            player.jump_ticks = JUMP_COOLDOWN_TICKS;
        }
    } else {
        player.jump_ticks = 0;
    }

    // The travel step, MCP `EntityLivingBase.java:2020-2023`.
    let strafe = intent.strafe * INPUT_DAMPING;
    let forward = intent.forward * INPUT_DAMPING;
    travel(player, strafe, forward, world);

    // MCP `EntityPlayerSP.java:904-907`: touching the ground ends a flight,
    // except for a spectator.
    if player.on_ground && player.flying && !player.no_clip {
        player.flying = false;
    }

    // The movement speed attribute is refreshed after the movement,
    // MCP `EntityPlayer.java:627-634`.
    player.speed_multiplier = if player.sprint_modifier {
        1.0 + SPRINT_SPEED_BONUS
    } else {
        1.0
    };
    player.jump_movement_factor = if player.sprinting {
        (f64::from(AIR_CONTROL) + f64::from(AIR_CONTROL) * SPRINT_AIR_CONTROL_BONUS) as f32
    } else {
        AIR_CONTROL
    };
    update_view_effects(player);
}

/// Refreshes the camera sway and the FOV modifier after the movement.
///
/// MCP `EntityPlayer.onLivingUpdate`, lines 636-654: the sway follows the
/// horizontal speed (capped, zero in the air) and the tilt follows the
/// vertical speed (zero on the ground). MCP `EntityRenderer`
/// `updateFovModifierHand` smooths the FOV modifier of the player.
fn update_view_effects(player: &mut Player) {
    let speed = player.velocity.x.hypot(player.velocity.z) as f32;
    let sway = if player.on_ground {
        speed.min(view::MAX_SWAY_SPEED)
    } else {
        0.0
    };
    let tilt = if player.on_ground {
        0.0
    } else {
        ((-player.velocity.y * 0.2).atan() * view::TILT_DEGREES) as f32
    };
    player.camera_sway += (sway - player.camera_sway) * view::SWAY_SMOOTHING;
    player.camera_tilt += (tilt - player.camera_tilt) * view::TILT_SMOOTHING;

    player.prev_fov_modifier = player.fov_modifier;
    let target = view::target_fov_modifier(
        player.flying,
        player.movement_speed * player.speed_multiplier / f64::from(player.walk_speed),
        player.bow_draw_ticks,
    );
    player.fov_modifier = view::smooth_fov_modifier(player.fov_modifier, target);
}

/// Refreshes [`Player::in_water`] and pushes the player along the current.
///
/// MCP `Entity.handleWaterMovement` (line 1101): in water the fall distance
/// is cleared, and entering it splashes with the motion the player has once
/// pushed (`resetHeight`).
fn update_water_state<S: BlockSource + ?Sized>(player: &mut Player, world: &S) {
    let was_in_water = player.in_water;
    player.in_water = media::handle_water_movement(player, world);
    if player.in_water {
        player.fall_distance = 0.0;
        if !was_in_water {
            player.step_facts.splash_velocity = Some(player.velocity);
        }
    }
}

/// The slipperiness of a block (MCP `Block.slipperiness`): ice and packed ice
/// 0.98 (`BlockIce.java:23`, `BlockPackedIce.java:12`), slime 0.8
/// (`BlockSlime.java:17`), every other block 0.6 (`Block.java:289`).
fn slipperiness(state: BlockState) -> f32 {
    match state.id() {
        79 | 174 => 0.98,
        SLIME_BLOCK => 0.8,
        _ => DEFAULT_SLIPPERINESS,
    }
}

/// The block the friction is read from: the one under the feet, at
/// `(floor(x), floor(minY) - 1, floor(z))` (MCP `EntityLivingBase.java:1603`).
fn block_below_feet<S: BlockSource + ?Sized>(player: &Player, world: &S) -> BlockState {
    world.block(
        player.position.x.floor() as i32,
        player.position.y.floor() as i32 - 1,
        player.position.z.floor() as i32,
    )
}

/// The block a move ends on: MCP `Entity.moveEntity` reads it at
/// `floor(posY - 0.20000000298023224D)` (the `float` 0.2 widened). The
/// fence fallback of the reference only changes which ordinary block is
/// read, never a slime block, so it is left out.
fn stood_on<S: BlockSource + ?Sized>(player: &Player, world: &S) -> BlockState {
    world.block(
        player.position.x.floor() as i32,
        (player.position.y - STOOD_ON_DEPTH).floor() as i32,
        player.position.z.floor() as i32,
    )
}

/// The vertical collision of a move: MCP `Entity.java:836-839` calls
/// `onLanded` on the block the move ends on. Every block clears the
/// vertical motion (`Block.java:1111`), except a slime block, which reverses
/// a downward motion unless the player sneaks (`BlockSlime.java:44-54`).
fn land(player: &mut Player, landed_on: BlockState) {
    if landed_on.id() == SLIME_BLOCK && !player.sneaking {
        if player.velocity.y < 0.0 {
            player.velocity.y = -player.velocity.y;
        }
    } else {
        player.velocity.y = 0.0;
    }
}

/// The block under a walking player acts on it (MCP `Entity.moveEntity`
/// calls `onEntityCollidedWithBlock` with the block the move ends on): a
/// slime block slows a player who neither bounces nor sneaks
/// (`BlockSlime.java:59-66`: below 0.1 of vertical motion, the horizontal
/// motion is scaled by `0.4 + |motionY| * 0.2`).
fn walk_on(player: &mut Player, block: BlockState) {
    let vertical = player.velocity.y.abs();
    if block.id() == SLIME_BLOCK && vertical < SLIME_WALK_LIMIT && !player.sneaking {
        let factor = SLIME_WALK_FACTOR + vertical * SLIME_WALK_BOUNCE_SHARE;
        player.velocity.x *= factor;
        player.velocity.z *= factor;
    }
}

/// Pushes a player whose corners are inside a normal cube sideways.
///
/// MCP `EntityPlayerSP.java:795-798` tests the four corners of the box, shrunk
/// to 35 % of the width, half a block above the feet. The vanilla client
/// never lifts the player out of a block.
fn push_out_of_blocks<S: BlockSource + ?Sized>(player: &mut Player, world: &S) {
    let inset = PLAYER_WIDTH * 0.35;
    let y = player.position.y + 0.5;
    let (x, z) = (player.position.x, player.position.z);
    for (dx, dz) in [
        (-inset, inset),
        (-inset, -inset),
        (inset, -inset),
        (inset, inset),
    ] {
        push_out_of_block(player, world, x + dx, y, z + dz);
    }
}

/// One corner of [`push_out_of_blocks`], MCP `EntityPlayerSP.java:437-505`:
/// the nearest open side among west, east, north and south, in that order of
/// preference on ties, sets the horizontal motion towards it.
fn push_out_of_block<S: BlockSource + ?Sized>(
    player: &mut Player,
    world: &S,
    x: f64,
    y: f64,
    z: f64,
) {
    let (block_x, block_y, block_z) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
    let open = |bx: i32, bz: i32| {
        !is_normal_cube(world.block(bx, block_y, bz))
            && !is_normal_cube(world.block(bx, block_y + 1, bz))
    };
    if open(block_x, block_z) {
        return;
    }
    let fraction_x = x - f64::from(block_x);
    let fraction_z = z - f64::from(block_z);
    let candidates = [
        (
            open(block_x - 1, block_z),
            fraction_x,
            DVec3::new(-PUSH_OUT_SPEED, 0.0, 0.0),
        ),
        (
            open(block_x + 1, block_z),
            1.0 - fraction_x,
            DVec3::new(PUSH_OUT_SPEED, 0.0, 0.0),
        ),
        (
            open(block_x, block_z - 1),
            fraction_z,
            DVec3::new(0.0, 0.0, -PUSH_OUT_SPEED),
        ),
        (
            open(block_x, block_z + 1),
            1.0 - fraction_z,
            DVec3::new(0.0, 0.0, PUSH_OUT_SPEED),
        ),
    ];
    let mut nearest: Option<(f64, DVec3)> = None;
    for (is_open, distance, push) in candidates {
        if is_open && nearest.map_or(distance < 9999.0, |(best, _)| distance < best) {
            nearest = Some((distance, push));
        }
    }
    if let Some((_, push)) = nearest {
        if push.x != 0.0 {
            player.velocity.x = push.x;
        } else {
            player.velocity.z = push.z;
        }
    }
}

/// The sprint state machine.
///
/// MCP `net/minecraft/client/entity/EntityPlayerSP.java:782-821`. The forward
/// threshold is compared against the input of the *previous* tick, because
/// the vanilla code reads the flag before it refreshes the input
/// (line 785 before line 786); that is what makes the double tap work.
fn update_sprint(player: &mut Player, intent: &InputIntent, was_sneaking: bool) {
    if player.sprinting_ticks_left > 0 {
        player.sprinting_ticks_left -= 1;
        if player.sprinting_ticks_left == 0 {
            player.set_sprinting(false);
        }
    }
    if player.sprint_toggle_timer > 0 {
        player.sprint_toggle_timer -= 1;
    }

    let was_above_threshold = player.previous_forward >= SPRINT_FORWARD_THRESHOLD;
    let above_threshold = intent.forward >= SPRINT_FORWARD_THRESHOLD;

    // MCP `EntityPlayerSP.java:799`: sprinting needs food above 6 points
    // (or the ability to fly); Blindness only stops a sprint from starting
    // (lines 801 and 811).
    let may_sprint = player.well_fed || player.allow_flying;
    let may_start = may_sprint && !player.blinded;

    // The double tap: the forward input crossed the threshold while the
    // player is on the ground and did not sneak on the previous tick
    // (`flag1 = movementInput.sneak` is read before the input is refreshed,
    // MCP `EntityPlayerSP.java:783`).
    if may_start
        && player.on_ground
        && !was_sneaking
        && !was_above_threshold
        && above_threshold
        && !player.sprinting
    {
        if player.sprint_toggle_timer == 0 && !intent.sprint {
            player.sprint_toggle_timer = SPRINT_TOGGLE_TICKS;
        } else {
            player.set_sprinting(true);
        }
    }

    // The sprint key starts the sprint on its own.
    if may_start && !player.sprinting && above_threshold && intent.sprint {
        player.set_sprinting(true);
    }

    // The sprint ends when the player slows down or hits a wall.
    if player.sprinting && (!above_threshold || player.collided_horizontally || !may_sprint) {
        player.set_sprinting(false);
    }

    player.previous_forward = intent.forward;
}

/// The flight toggle and the vertical flying input.
///
/// MCP `EntityPlayerSP.onLivingUpdate`, lines 823-861: a spectator always
/// flies; otherwise the second press of the jump key within
/// [`FLY_TOGGLE_TICKS`] ticks toggles the flight. While flying, jump and
/// sneak accelerate upwards and downwards.
fn update_flight(player: &mut Player, intent: &InputIntent) {
    if player.fly_toggle_timer > 0 {
        player.fly_toggle_timer -= 1;
    }
    if player.allow_flying {
        if player.no_clip {
            player.flying = true;
        } else if !player.previous_jump && intent.jump {
            if player.fly_toggle_timer == 0 {
                player.fly_toggle_timer = FLY_TOGGLE_TICKS;
            } else {
                player.flying = !player.flying;
                player.fly_toggle_timer = 0;
            }
        }
    }
    player.previous_jump = intent.jump;

    if player.flying {
        let lift = f64::from(player.fly_speed * FLY_VERTICAL_FACTOR);
        if intent.sneak {
            player.velocity.y -= lift;
        }
        if intent.jump {
            player.velocity.y += lift;
        }
    }
}

/// The horizontal and vertical integration of one tick: the branch of the
/// medium the player is in.
///
/// MCP `EntityPlayer.moveEntityWithHeading` keeps the flight to itself and
/// leaves the rest to `EntityLivingBase.moveEntityWithHeading`
/// (lines 1591-1735): water, then lava, then the land.
fn travel<S: BlockSource + ?Sized>(player: &mut Player, strafe: f32, forward: f32, world: &S) {
    if player.flying || player.no_clip {
        travel_on_land(player, strafe, forward, world);
    } else if player.in_water {
        swim(player, strafe, forward, world);
    } else if media::is_in_lava(player, world) {
        wade_through_lava(player, strafe, forward, world);
    } else {
        travel_on_land(player, strafe, forward, world);
    }
}

/// The water branch of MCP `EntityLivingBase.moveEntityWithHeading`
/// (lines 1690-1716): an acceleration of 0.02 and a friction of 0.8, both
/// moved towards the land values by Depth Strider.
fn swim<S: BlockSource + ?Sized>(player: &mut Player, strafe: f32, forward: f32, world: &S) {
    let start_y = player.position.y;
    // The reference computes these in `float`.
    let mut friction = WATER_FRICTION;
    let mut acceleration = LIQUID_ACCELERATION;
    let mut strider = f32::from(player.depth_strider.min(DEPTH_STRIDER_MAX));
    if !player.on_ground {
        strider *= 0.5;
    }
    if strider > 0.0 {
        // MCP `EntityLivingBase.java:1709` reads `getAIMoveSpeed()`, which
        // `EntityPlayer.java:1814` overrides to read the attribute live, with the
        // sprint modifier applied this tick (bytecode `pr.g`: `invokevirtual
        // bI()F`, `wn.bI()`); the cached `speed_multiplier` would give it one
        // tick late (phases E.3 to E.5).
        let move_speed = ai_move_speed(player);
        friction += (DEPTH_STRIDER_FRICTION - friction) * strider / 3.0;
        acceleration += (move_speed - acceleration) * strider / 3.0;
    }
    move_flying(player, strafe, forward, acceleration);
    move_player(player, world);
    player.velocity.x *= f64::from(friction);
    player.velocity.y *= f64::from(WATER_FRICTION);
    player.velocity.z *= f64::from(friction);
    player.velocity.y -= LIQUID_GRAVITY;
    climb_out_of_liquid(player, start_y, world);
}

/// The lava branch of MCP `EntityLivingBase.moveEntityWithHeading`
/// (lines 1718-1731): an acceleration of 0.02 and a friction of 0.5.
fn wade_through_lava<S: BlockSource + ?Sized>(
    player: &mut Player,
    strafe: f32,
    forward: f32,
    world: &S,
) {
    let start_y = player.position.y;
    move_flying(player, strafe, forward, LIQUID_ACCELERATION);
    move_player(player, world);
    player.velocity *= 0.5;
    player.velocity.y -= LIQUID_GRAVITY;
    climb_out_of_liquid(player, start_y, world);
}

/// A swimmer blocked by a wall whose top is free and dry is lifted out with
/// `motionY = 0.3` (MCP `EntityLivingBase.java:1712-1715`, `1727-1730`).
fn climb_out_of_liquid<S: BlockSource + ?Sized>(player: &mut Player, start_y: f64, world: &S) {
    let lift = player.velocity.y + CLIMB_OUT_HEIGHT - player.position.y + start_y;
    let offset = DVec3::new(player.velocity.x, lift, player.velocity.z);
    if player.collided_horizontally && media::is_free_of_blocks_and_liquid(player, offset, world) {
        player.velocity.y = CLIMB_OUT_MOTION;
    }
}

/// The land branch of MCP `EntityLivingBase.moveEntityWithHeading`
/// (lines 1597-1672) and the flight of `EntityPlayer`, with the ladder
/// rules.
fn travel_on_land<S: BlockSource + ?Sized>(
    player: &mut Player,
    strafe: f32,
    forward: f32,
    world: &S,
) {
    // MCP `EntityLivingBase.java:1599-1604`: the block below the feet sets
    // the friction on the ground; it is read before the move, so the same
    // value drives the acceleration and the damping.
    let friction = if player.on_ground {
        slipperiness(block_below_feet(player, world)) * GROUND_FRICTION
    } else {
        GROUND_FRICTION
    };
    let flying = player.flying;
    let kept_vertical = player.velocity.y;
    // All in `float`, as `moveEntityWithHeading` computes it.
    let speed = if flying && !player.on_ground {
        // MCP `EntityPlayer.java:1798`: the flying speed replaces the air
        // control and doubles while sprinting.
        player.fly_speed * if player.sprinting { 2.0 } else { 1.0 }
    } else if player.on_ground {
        // MCP `EntityLivingBase.java:1606-1612` reads `getAIMoveSpeed()`, which
        // `EntityPlayer.java:1814` overrides to read the movement-speed
        // attribute live: the sprint modifier `EntityPlayerSP` applied this tick
        // (before the move) is already in it. The cached `speed_multiplier` is
        // refreshed after the move and would give the sprint one tick late
        // (phase E.3, bytecode `wn.bI()`).
        ai_move_speed(player) * (MOVE_SPEED_NUMERATOR / (friction * friction * friction))
    } else {
        // MCP `EntityLivingBase.java:1613-1616`.
        player.jump_movement_factor
    };
    move_flying(player, strafe, forward, speed);

    // A ladder caps the motion, MCP `EntityLivingBase.java:1625-1643`.
    if !flying && media::is_on_ladder(player, world) {
        player.fall_distance = 0.0;
        player.velocity.x = player.velocity.x.clamp(-LADDER_SPEED, LADDER_SPEED);
        player.velocity.z = player.velocity.z.clamp(-LADDER_SPEED, LADDER_SPEED);
        player.velocity.y = player.velocity.y.max(-LADDER_FALL_SPEED);
        // A sneaking player holds on to the ladder.
        if player.sneaking && player.velocity.y < 0.0 {
            player.velocity.y = 0.0;
        }
    }

    move_player(player, world);

    // Walking into the wall climbs it, MCP `EntityLivingBase.java:1647-1650`.
    if !flying && player.collided_horizontally && media::is_on_ladder(player, world) {
        player.velocity.y = LADDER_CLIMB;
    }

    // MCP `EntityLivingBase.java:1664`: `(int)posX`, a truncation, picks the
    // column; a missing one holds the player instead of pulling it down.
    let column_loaded = world.is_column_loaded(player.position.x as i32, player.position.z as i32);
    finish_travel(player, friction, flying, kept_vertical, column_loaded);
}

/// Accelerates the player along its look by `speed`.
///
/// `moveFlying`, MCP `net/minecraft/entity/Entity.java:1224-1245`: the whole
/// computation is in `float`, with the `MathHelper` table ([`mth`]), and
/// only the two sums are widened to `double` (ADR-0076).
fn move_flying(player: &mut Player, strafe: f32, forward: f32, speed: f32) {
    let norm = strafe * strafe + forward * forward;
    if norm >= 1.0e-4 {
        let length = mth::sqrt_float(norm).max(1.0);
        let scale = speed / length;
        let strafe = strafe * scale;
        let forward = forward * scale;
        let angle = mth::radians(player.yaw);
        let (sin_yaw, cos_yaw) = (mth::sin(angle), mth::cos(angle));
        player.velocity.x += f64::from(strafe * cos_yaw - forward * sin_yaw);
        player.velocity.z += f64::from(forward * cos_yaw + strafe * sin_yaw);
    }
}

/// The movement speed the movement reads (MCP `EntityPlayer.getAIMoveSpeed`):
/// the attribute with this tick's sprint modifier, narrowed to `float`.
fn ai_move_speed(player: &Player) -> f32 {
    let sprint = if player.sprint_modifier {
        1.0 + SPRINT_SPEED_BONUS
    } else {
        1.0
    };
    (player.movement_speed * sprint) as f32
}

/// Moves the player by its motion through the world.
///
/// `moveEntity`, MCP `net/minecraft/entity/Entity.java:588-844`: the
/// collision-resolved move, the axes that were blocked lose their motion, a
/// vertical collision lands the player, and the blocks the player overlaps
/// act on it (`doBlockCollisions`, line 887).
fn move_player<S: BlockSource + ?Sized>(player: &mut Player, world: &S) {
    if player.no_clip {
        // MCP `Entity.java:595-600`: no collision at all.
        player.move_bounds(player.velocity);
        player.on_ground = false;
        player.collided_horizontally = false;
        return;
    }
    let mut delta = player.velocity;
    // A cobweb touched by the last move slows this one and clears the
    // motion, MCP `Entity.java:602-611`.
    if player.in_web {
        player.in_web = false;
        delta *= DVec3::new(0.25, WEB_VERTICAL_FACTOR, 0.25);
        player.velocity = DVec3::ZERO;
    }
    let was_on_ground = player.on_ground;
    let options = MoveOptions {
        step_height: STEP_HEIGHT,
        sneaking: player.sneaking,
        on_ground: player.on_ground,
    };
    let result = match border_walls(player) {
        Some(walls) => collision::move_entity(
            player.bounding_box(),
            delta,
            &Bordered { world, walls },
            options,
        ),
        None => collision::move_entity(player.bounding_box(), delta, world, options),
    };
    player.set_bounds(result.bounds);
    if !player.flying {
        // MCP `Entity.moveEntity` line 862, skipped while flying
        // (`EntityPlayer.canTriggerWalking`).
        player.walk_distance += result.delta.x.hypot(result.delta.z) as f32 * 0.6;
    }
    player.collided_horizontally = result.blocked_horizontally;
    player.on_ground = result.on_ground;
    // MCP `EntityLivingBase.updateFallState` (line 226) checks the water
    // again from the new position when the tick started dry: the current
    // pushes a player that just moved into it once more, before the blocked
    // axes lose their motion. A shallow stream, where the player bobs in and
    // out of the scanned range, does that almost every other tick.
    if !player.in_water {
        update_water_state(player, world);
    }
    // MCP `Entity.updateFallState`.
    let landed_fall = if result.on_ground {
        player.fall_distance
    } else {
        0.0
    };
    if result.on_ground {
        player.fall_distance = 0.0;
    } else if result.delta.y < 0.0 {
        player.fall_distance -= result.delta.y as f32;
    }
    if result.blocked_x {
        player.velocity.x = 0.0;
    }
    if result.blocked_z {
        player.velocity.z = 0.0;
    }
    let landed_on = stood_on(player, world);
    if result.blocked_vertically {
        land(player, landed_on);
    }
    // `canTriggerWalking` and the safe-walk flag of `Entity.moveEntity`.
    let walks = !player.flying && !(was_on_ground && player.sneaking);
    if walks && player.on_ground {
        walk_on(player, landed_on);
    }
    // The footsteps read the motion before `doBlockCollisions` changes it.
    player.step_facts = StepFacts {
        moved: true,
        walks,
        delta: result.delta,
        velocity: player.velocity,
        landed_fall,
        splash_velocity: player.step_facts.splash_velocity,
    };
    media::collide_with_blocks(player, world);
}

/// The border the move collides with, if the player is inside it, and the
/// update of [`Player::outside_border`].
///
/// MCP `World.getCollidingBoundingBoxes` tests `isInsideBorder` (the walls
/// moved out by a block, or in by a block for a player already outside) and
/// flips `outsideBorder` to match. The flag settles on the first query of a
/// move, and the reference queries again from the same position, so one test
/// per move gives the same walls as the reference.
fn border_walls(player: &mut Player) -> Option<BorderBounds> {
    let walls = player.border?;
    let margin = if player.outside_border { -1.0 } else { 1.0 };
    let inside = walls.contains_point(player.position.x, player.position.z, margin);
    player.outside_border = !inside;
    inside.then_some(walls)
}

/// Gravity and friction, MCP `EntityLivingBase.java:1666-1671`; a flying
/// player keeps 60 % of the vertical motion it had before the move instead
/// (MCP `EntityPlayer.java:1800`).
fn finish_travel(
    player: &mut Player,
    friction: f32,
    flying: bool,
    kept_vertical: f64,
    column_loaded: bool,
) {
    if column_loaded {
        player.velocity.y -= GRAVITY;
    } else {
        // MCP `EntityLivingBase.java:1664-1675`: over a column the server has
        // not sent, the client sinks at a steady 0.1 (stops at y = 0).
        player.velocity.y = if player.position.y > 0.0 {
            -UNLOADED_SINK_SPEED
        } else {
            0.0
        };
    }
    player.velocity.y *= VERTICAL_DAMPING;
    player.velocity.x *= f64::from(friction);
    player.velocity.z *= f64::from(friction);
    if flying {
        player.velocity.y = kept_vertical * FLY_VERTICAL_KEEP;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{RawInput, SNEAK_INPUT_SCALE};
    use crate::shapes::BlockSource;
    use std::collections::HashMap;
    use umicraft_world::BlockState;

    // The `float` constants of the module, widened for the `f64` arithmetic of
    // the expectations below (they shadow the glob import).
    const INPUT_DAMPING: f64 = super::INPUT_DAMPING as f64;
    const MOVE_SPEED_NUMERATOR: f64 = super::MOVE_SPEED_NUMERATOR as f64;
    const AIR_CONTROL: f64 = super::AIR_CONTROL as f64;
    const GROUND_FRICTION: f64 = super::GROUND_FRICTION as f64;

    /// A block source backed by a hash map, for tests.
    #[derive(Debug, Default)]
    struct TestBlocks {
        blocks: HashMap<(i32, i32, i32), BlockState>,
    }

    impl TestBlocks {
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

    fn flat_world() -> TestBlocks {
        // A stone floor at y = 0.
        let mut blocks = Vec::new();
        for x in -64..64 {
            for z in -64..64 {
                blocks.push((x, 0, z, BlockState::new(1, 0)));
            }
        }
        TestBlocks::with(&blocks)
    }

    /// The friction on an ordinary block: `0.6 * 0.91`
    /// (MCP `EntityLivingBase.java:1603`).
    fn stone_friction() -> f64 {
        // A `float` product, widened (MCP `EntityLivingBase.java:1603`).
        f64::from(super::DEFAULT_SLIPPERINESS * super::GROUND_FRICTION)
    }

    /// The acceleration the player gains per tick while walking.
    ///
    /// MCP `EntityLivingBase.java:1606` gives `0.16277136 / f^3`, the
    /// movement speed attribute is `0.1` and the input is damped by `0.98`
    /// (line 2020).
    fn walk_acceleration() -> f64 {
        INPUT_DAMPING * WALK_SPEED * (MOVE_SPEED_NUMERATOR / stone_friction().powi(3))
    }

    /// The speed a walking player converges to.
    ///
    /// The motion is damped *after* the acceleration was added to it
    /// (MCP `EntityLivingBase.java:1618-1671`), so the steady state is
    /// `acceleration * f / (1 - f)`.
    fn walk_speed() -> f64 {
        walk_acceleration() * stone_friction() / (1.0 - stone_friction())
    }

    #[test]
    fn a_walking_player_reaches_the_expected_speed() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.0, 1.0, 0.0));
        let intent = InputIntent::walking(0.0);
        // The player walks towards +Z (yaw 0 is south in Minecraft). The speed
        // converges with the ground friction, so the test waits for it.
        for _ in 0..200 {
            step(&mut player, &intent, &world);
        }
        let speed = player.velocity.z;
        let expected = walk_speed();
        assert!(
            (speed - expected).abs() < 1e-6,
            "expected {expected}, got {speed}"
        );
    }

    #[test]
    fn a_sprinting_player_is_thirty_per_cent_faster() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.0, 1.0, 0.0));
        let mut intent = InputIntent::walking(0.0);
        intent.sprint = true;
        for _ in 0..200 {
            step(&mut player, &intent, &world);
        }
        let speed = player.velocity.z;
        let expected = walk_speed() * (1.0 + SPRINT_SPEED_BONUS);
        assert!(
            (speed - expected).abs() < 1e-6,
            "expected {expected}, got {speed}"
        );
        assert!(player.sprinting);
    }

    /// A player standing still on the stone floor, settled on the ground.
    fn settled_on_stone() -> (TestBlocks, Player) {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.5, 1.0, 0.5));
        for _ in 0..5 {
            step(&mut player, &InputIntent::still(0.0), &world);
        }
        assert!(player.on_ground && !player.sprinting);
        (world, player)
    }

    /// Phase E.3/E.4: the first sprint tick on the ground already has the
    /// sprint factor. Vanilla `EntityPlayer.getAIMoveSpeed()` reads the
    /// attribute live, with the modifier `setSprinting` applied this tick. The
    /// reference run of scenario `e1` (vanilla 1.8.9) gives `mz = 0.06956039…`
    /// after the first sprint tick, and the old cached factor gave `0.053508`.
    #[test]
    fn the_first_sprint_tick_on_the_ground_uses_the_sprint_factor() {
        let (world, mut player) = settled_on_stone();
        let mut intent = InputIntent::walking(0.0);
        intent.sprint = true;
        step(&mut player, &intent, &world);
        assert!(player.sprinting);
        // The vanilla 1.8.9 value of the reference run (`reports/phase_e2_data`,
        // first `sprint` row), to the bit since ADR-0076.
        assert_eq!(player.velocity.z, 0.069_560_397_717_570_05);
        // The old result, one tick late, is gone.
        assert!((player.velocity.z - 0.053_508).abs() > 0.01);
    }

    /// The air control keeps its one-tick delay: `jumpMovementFactor` is set
    /// after the move (`EntityPlayer.onLivingUpdate`), so the first sprint tick
    /// in the air uses 0.02 and the next one 0.026. The reference run shows
    /// exactly this (probe column `jump_movement_factor`).
    #[test]
    fn the_air_control_of_a_sprint_still_lags_by_one_tick() {
        let world = flat_world();
        // Far above the floor: no landing in two ticks.
        let mut player = Player::new(DVec3::new(0.5, 30.0, 0.5));
        let mut intent = InputIntent::walking(0.0);
        intent.sprint = true;

        step(&mut player, &intent, &world);
        assert!(player.sprinting && !player.on_ground);
        // `moveFlying` scales the damped input in `float`; the motion widens it.
        let air = f64::from(super::GROUND_FRICTION);
        let first = f64::from(super::INPUT_DAMPING * super::AIR_CONTROL) * air;
        assert!(
            (player.velocity.z - first).abs() < 1e-12,
            "first air tick uses 0.02: expected {first}, got {}",
            player.velocity.z
        );

        step(&mut player, &intent, &world);
        // The motion is damped after the acceleration is added.
        let sprint_air = (AIR_CONTROL + AIR_CONTROL * SPRINT_AIR_CONTROL_BONUS) as f32;
        let second = (first + f64::from(super::INPUT_DAMPING * sprint_air)) * air;
        assert!(
            (player.velocity.z - second).abs() < 1e-12,
            "second air tick uses 0.026: expected {second}, got {}",
            player.velocity.z
        );
    }

    /// The tick on which the sprint ends, with W still held, already loses the
    /// bonus on the ground: the attribute is read live after `setSprinting(false)`.
    /// The sprint is ended here by the hunger rule (`EntityPlayerSP.java:799-815`),
    /// the one deterministic way a held W stops a sprint in this model.
    #[test]
    fn the_tick_a_sprint_ends_on_the_ground_loses_the_bonus_at_once() {
        let (world, mut player) = settled_on_stone();
        let mut intent = InputIntent::walking(0.0);
        intent.sprint = true;
        for _ in 0..30 {
            step(&mut player, &intent, &world);
        }
        assert!(player.sprinting);
        let before = player.velocity.z;

        player.well_fed = false;
        step(&mut player, &intent, &world);
        assert!(
            !player.sprinting,
            "the hunger rule ends the sprint this tick"
        );
        // `getAIMoveSpeed` without the modifier, all in `float`.
        let ground = super::DEFAULT_SLIPPERINESS * super::GROUND_FRICTION;
        let factor = super::MOVE_SPEED_NUMERATOR / (ground * ground * ground);
        let plain_acceleration = f64::from(super::INPUT_DAMPING * (WALK_SPEED as f32 * factor));
        // The motion is damped after the acceleration is added.
        let expected = (before + plain_acceleration) * stone_friction();
        assert!(
            (player.velocity.z - expected).abs() < 1e-12,
            "expected {expected} (no bonus), got {}",
            player.velocity.z
        );
    }

    #[test]
    fn a_sneaking_player_is_thirty_per_cent_slower() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.0, 1.0, 0.0));
        // The sneak scaling happens in the input layer, MCP
        // `MovementInputFromOptions.java:44-45`.
        let intent = RawInput {
            forward: 1.0,
            sneak: true,
            ..RawInput::default()
        }
        .to_intent();
        for _ in 0..200 {
            step(&mut player, &intent, &world);
        }
        let speed = player.velocity.z;
        let expected = walk_speed() * SNEAK_INPUT_SCALE as f64;
        assert!(
            (speed - expected).abs() < 1e-6,
            "expected {expected}, got {speed}"
        );
    }

    #[test]
    fn a_jump_reaches_the_expected_height() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.0, 1.0, 0.0));
        let mut intent = InputIntent::still(0.0);
        intent.jump = true;
        let mut highest = player.position.y;
        for _ in 0..20 {
            step(&mut player, &intent, &world);
            highest = highest.max(player.position.y);
        }
        // The jump rises 0.42F in the first tick and then decays by
        // `(v - 0.08) * 0.98F` every tick (MCP `EntityLivingBase.java:1666`).
        // The last rise of 0.00298 is dropped because it is below the 0.005
        // motion epsilon (MCP `EntityLivingBase.java:1968`). The height is
        // the peak of the vanilla 1.8.9 capture (`reports/phase_e2_data`,
        // phase `jump1`: y 5.249187078744681 from a floor at 4).
        assert_eq!(highest - 1.0, 1.249_187_078_744_681);
    }

    #[test]
    fn gravity_pulls_the_player_down() {
        let world = TestBlocks::default();
        let mut player = Player::new(DVec3::new(0.0, 10.0, 0.0));
        step(&mut player, &InputIntent::still(0.0), &world);
        // The first tick: the player moves by the old velocity and then
        // gravity is applied (MCP `EntityLivingBase.java:1666`).
        assert_eq!(player.position.y, 10.0);
        // `(0 - 0.08) * 0.9800000190734863`, the `my` of every vanilla capture.
        assert_eq!(player.velocity.y, -0.078_400_001_525_878_9);
    }

    #[test]
    fn the_player_lands_on_the_ground() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.0, 5.0, 0.0));
        for _ in 0..200 {
            step(&mut player, &InputIntent::still(0.0), &world);
        }
        assert!(player.on_ground);
        assert!((player.position.y - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_air_control_is_weaker_than_the_ground_speed() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.0, 10.0, 0.0));
        let intent = InputIntent::walking(0.0);
        // The player is in the air, so the air control factor of 0.02 is used
        // (MCP `EntityLivingBase.java:1615`).
        step(&mut player, &intent, &world);
        let air = player.velocity.z;
        assert!(!player.on_ground);
        // 0.98 * 0.02 = 0.0196, damped by 0.91.
        assert!((air - 0.0196 * 0.91).abs() < 1e-9);

        // On the ground the acceleration is the movement speed attribute
        // instead (MCP `EntityLivingBase.java:1611`).
        let mut grounded = Player::new(DVec3::new(0.0, 1.0, 0.0));
        grounded.on_ground = true;
        step(&mut grounded, &intent, &world);
        assert!(grounded.velocity.z > air);
    }

    #[test]
    fn the_player_stands_on_a_slab() {
        // A stone floor at y = 0 and a stone slab on top of the block at z = 2,
        // so the slab's top is at y = 1.5.
        let world = TestBlocks::with(&[
            (0, 0, 0, BlockState::new(1, 0)),
            (0, 0, 1, BlockState::new(1, 0)),
            (0, 0, 2, BlockState::new(1, 0)),
            (0, 1, 2, BlockState::new(44, 0)),
        ]);
        let mut player = Player::new(DVec3::new(0.0, 1.0, 0.0));
        let intent = InputIntent::walking(0.0);
        for _ in 0..40 {
            step(&mut player, &intent, &world);
            if player.position.z > 2.2 {
                break;
            }
        }
        assert!(
            (player.position.y - 1.5).abs() < 1e-9,
            "the player must stand on the slab, got {}",
            player.position.y
        );
    }

    #[test]
    fn a_double_tap_starts_the_sprint() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.0, 1.0, 0.0));
        // Let the player settle on the ground first.
        step(&mut player, &InputIntent::still(0.0), &world);
        step(&mut player, &InputIntent::still(0.0), &world);
        assert!(player.on_ground);

        // The first tap starts the toggle timer (MCP `EntityPlayerSP.java:805`).
        step(&mut player, &InputIntent::walking(0.0), &world);
        assert!(!player.sprinting);
        assert_eq!(player.sprint_toggle_timer, SPRINT_TOGGLE_TICKS);

        // Releasing the key and pressing it again inside the window starts the
        // sprint (MCP `EntityPlayerSP.java:801-811`).
        step(&mut player, &InputIntent::still(0.0), &world);
        step(&mut player, &InputIntent::walking(0.0), &world);
        assert!(player.sprinting);
        assert_eq!(player.sprinting_ticks_left, SPRINT_DURATION_TICKS);
    }

    /// Regression: the double tap read the sneak key of the current tick.
    /// Vanilla reads the previous one, so letting go of sneak and pressing
    /// forward on the same tick does not count as a tap.
    #[test]
    fn a_tap_on_the_tick_sneak_is_released_does_not_count() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.0, 1.0, 0.0));
        step(&mut player, &InputIntent::still(0.0), &world);
        step(&mut player, &InputIntent::still(0.0), &world);
        let mut sneaking = InputIntent::still(0.0);
        sneaking.sneak = true;
        step(&mut player, &sneaking, &world);
        step(&mut player, &InputIntent::walking(0.0), &world);
        assert_eq!(player.sprint_toggle_timer, 0, "no tap was counted");
        // The next tap, a tick after the sneak, counts again.
        step(&mut player, &InputIntent::still(0.0), &world);
        step(&mut player, &InputIntent::walking(0.0), &world);
        assert_eq!(player.sprint_toggle_timer, SPRINT_TOGGLE_TICKS);
    }

    /// A stone floor at y = 10 for z < 3 and at y = 9 for z >= 3: a one
    /// block ledge in front of a player walking towards +Z.
    fn ledge() -> TestBlocks {
        let mut blocks = Vec::new();
        for x in -4..4 {
            for z in -4..32 {
                let top = if z < 3 { 10 } else { 9 };
                blocks.push((x, top, z, BlockState::new(1, 0)));
            }
        }
        TestBlocks::with(&blocks)
    }

    /// Regression: the vertical motion piled up while the player walked, so
    /// walking off a ledge dropped the whole block in one tick.
    #[test]
    fn walking_off_a_ledge_falls_with_gravity() {
        let world = ledge();
        let mut player = Player::new(DVec3::new(0.5, 11.0, 0.5));
        let intent = InputIntent::walking(0.0);
        let mut previous = player.position.y;
        let mut falling_ticks = 0;
        for _ in 0..60 {
            step(&mut player, &intent, &world);
            let drop = previous - player.position.y;
            assert!(drop < 0.5, "the player dropped {drop} blocks in one tick");
            if drop > 0.0 {
                falling_ticks += 1;
            }
            previous = player.position.y;
        }
        assert!(
            (player.position.y - 10.0).abs() < 1e-9,
            "landed below the ledge"
        );
        assert!(falling_ticks >= 4, "the fall took {falling_ticks} ticks");
    }

    /// MCP `Block.onLanded` (`Block.java:1111`) clears the vertical motion on
    /// every vertical collision.
    #[test]
    fn the_vertical_motion_does_not_pile_up_on_the_ground() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.0, 1.0, 0.0));
        for _ in 0..40 {
            step(&mut player, &InputIntent::still(0.0), &world);
        }
        assert!(player.on_ground);
        // Cleared on landing, then one tick of gravity: (0 - 0.08) * 0.98F.
        assert_eq!(player.velocity.y, -0.078_400_001_525_878_9);
    }

    /// The distance a walking player covers per tick on a plain block:
    /// `a / (1 - f)` with `f = 0.6 * 0.91` and
    /// `a = 0.98 * 0.1 * 0.16277136 / f^3` (MCP `EntityLivingBase.java:1599-1671`).
    #[test]
    fn the_walking_distance_per_tick_matches_vanilla() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.0, 1.0, 0.0));
        let intent = InputIntent::walking(0.0);
        for _ in 0..100 {
            step(&mut player, &intent, &world);
        }
        let before = player.position.z;
        step(&mut player, &intent, &world);
        let per_tick = player.position.z - before;
        let friction = 0.6 * GROUND_FRICTION;
        let acceleration = 0.98 * WALK_SPEED * MOVE_SPEED_NUMERATOR / friction.powi(3);
        let expected = acceleration / (1.0 - friction);
        assert!(
            (per_tick - expected).abs() < 1e-6,
            "expected {expected}, got {per_tick}"
        );
    }

    /// The distance a player slides after releasing the key, on `floor`.
    fn slide(floor: BlockState) -> f64 {
        let mut blocks = Vec::new();
        for x in -4..4 {
            for z in -4..64 {
                blocks.push((x, 0, z, floor));
            }
        }
        let world = TestBlocks::with(&blocks);
        let mut player = Player::new(DVec3::new(0.5, 1.0, 0.5));
        for _ in 0..40 {
            step(&mut player, &InputIntent::walking(0.0), &world);
        }
        let released = player.position.z;
        for _ in 0..40 {
            step(&mut player, &InputIntent::still(0.0), &world);
        }
        player.position.z - released
    }

    /// Ice (0.98) is more slippery than a plain block (0.6), MCP
    /// `BlockIce.java:23`.
    #[test]
    fn ice_slides_further_than_stone() {
        let stone = slide(BlockState::new(1, 0));
        let ice = slide(BlockState::new(79, 0));
        assert!(ice > stone * 3.0, "ice {ice}, stone {stone}");
    }

    /// MCP `BlockSlime.onLanded` (`BlockSlime.java:44`): a falling player
    /// bounces back, unless it sneaks.
    #[test]
    fn a_slime_block_bounces_a_player_that_does_not_sneak() {
        let world = TestBlocks::with(&[(0, 0, 0, BlockState::new(165, 0))]);
        let mut player = Player::new(DVec3::new(0.5, 3.0, 0.5));
        let mut bounced = false;
        for _ in 0..30 {
            step(&mut player, &InputIntent::still(0.0), &world);
            bounced |= player.velocity.y > 0.0;
        }
        assert!(bounced, "the slime block did not bounce");

        let mut sneaking = Player::new(DVec3::new(0.5, 3.0, 0.5));
        let mut intent = InputIntent::still(0.0);
        intent.sneak = true;
        for _ in 0..30 {
            step(&mut sneaking, &intent, &world);
            assert!(sneaking.velocity.y <= 0.0, "a sneaking player bounced");
        }
    }

    /// MCP `EntityPlayerSP.pushOutOfBlocks` (`EntityPlayerSP.java:437`): a
    /// player whose corner is inside a normal cube is pushed sideways towards
    /// the nearest open side, never lifted.
    #[test]
    fn a_player_inside_a_full_block_is_pushed_sideways() {
        let mut blocks = Vec::new();
        for x in -4..4 {
            for z in -4..4 {
                blocks.push((x, 0, z, BlockState::new(1, 0)));
            }
        }
        // A two-block stone pillar that the player's west corners overlap.
        blocks.push((0, 1, 0, BlockState::new(1, 0)));
        blocks.push((0, 2, 0, BlockState::new(1, 0)));
        let world = TestBlocks::with(&blocks);
        let mut player = Player::new(DVec3::new(0.25, 1.0, 0.5));
        player.on_ground = true;
        step(&mut player, &InputIntent::still(0.0), &world);
        assert!(
            player.position.x < 0.25,
            "pushed west, got {}",
            player.position.x
        );
        assert!((player.position.y - 1.0).abs() < 1e-9, "never lifted");
    }

    /// Plants have no collision box and are not normal cubes: standing in
    /// tall grass neither lifts nor pushes the player.
    #[test]
    fn a_player_in_tall_grass_stays_put() {
        let mut blocks = Vec::new();
        for x in -4..4 {
            for z in -4..4 {
                blocks.push((x, 0, z, BlockState::new(2, 0)));
            }
        }
        blocks.push((0, 1, 0, BlockState::new(31, 1)));
        let world = TestBlocks::with(&blocks);
        let mut player = Player::new(DVec3::new(0.5, 1.0, 0.5));
        player.on_ground = true;
        for _ in 0..5 {
            step(&mut player, &InputIntent::still(0.0), &world);
        }
        assert_eq!(player.position, DVec3::new(0.5, 1.0, 0.5));
    }

    fn flying_player() -> Player {
        let mut player = Player::new(DVec3::new(0.5, 10.0, 0.5));
        player.allow_flying = true;
        player
    }

    fn jump_intent(jump: bool) -> InputIntent {
        InputIntent {
            jump,
            ..InputIntent::default()
        }
    }

    #[test]
    fn a_double_tap_of_jump_toggles_the_flight() {
        let world = TestBlocks::default();
        let mut player = flying_player();
        for jump in [true, false, true] {
            step(&mut player, &jump_intent(jump), &world);
        }
        assert!(player.flying);
        for jump in [false, true] {
            step(&mut player, &jump_intent(jump), &world);
            step(&mut player, &jump_intent(false), &world);
        }
        assert!(player.flying, "one press alone does not toggle");
    }

    #[test]
    fn a_player_who_may_not_fly_ignores_the_double_tap() {
        let world = TestBlocks::default();
        let mut player = Player::new(DVec3::new(0.5, 10.0, 0.5));
        for jump in [true, false, true] {
            step(&mut player, &jump_intent(jump), &world);
        }
        assert!(!player.flying);
    }

    #[test]
    fn a_flying_player_rises_while_jump_is_held_and_hovers_after() {
        let world = TestBlocks::default();
        let mut player = flying_player();
        player.flying = true;
        for _ in 0..10 {
            step(&mut player, &jump_intent(true), &world);
        }
        assert!(player.position.y > 10.5, "y = {}", player.position.y);
        // The lift dies out (60 % per tick) instead of turning into a fall.
        for _ in 0..30 {
            step(&mut player, &jump_intent(false), &world);
        }
        let height = player.position.y;
        for _ in 0..30 {
            step(&mut player, &jump_intent(false), &world);
        }
        assert!(
            (player.position.y - height).abs() < 0.01,
            "the flight must not fall like a jump"
        );
    }

    #[test]
    fn a_flying_player_that_lands_stops_flying() {
        let world = flat_world();
        let mut player = flying_player();
        player.set_position(DVec3::new(0.5, 1.0, 0.5));
        player.flying = true;
        let sneak = InputIntent {
            sneak: true,
            ..InputIntent::default()
        };
        for _ in 0..20 {
            step(&mut player, &sneak, &world);
        }
        assert!(player.on_ground);
        assert!(!player.flying);
    }

    #[test]
    fn a_no_clip_player_flies_through_blocks_and_stays_flying() {
        let world = flat_world();
        let mut player = flying_player();
        player.no_clip = true;
        player.set_position(DVec3::new(0.5, 3.0, 0.5));
        let sneak = InputIntent {
            sneak: true,
            ..InputIntent::default()
        };
        for _ in 0..40 {
            step(&mut player, &sneak, &world);
        }
        assert!(player.position.y < 0.0, "y = {}", player.position.y);
        assert!(player.flying, "a spectator keeps flying");
    }

    #[test]
    fn walking_accumulates_the_bobbing_distance_and_sway() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.5, 1.0, 0.5));
        for _ in 0..20 {
            step(&mut player, &InputIntent::walking(0.0), &world);
        }
        // About 0.22 blocks per tick at the end, 0.6 per block.
        assert!(player.walk_distance > 1.0, "{}", player.walk_distance);
        assert!(player.camera_sway > 0.05, "{}", player.camera_sway);
        assert!(player.prev_walk_distance < player.walk_distance);
    }

    #[test]
    fn a_standing_player_does_not_bob() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.5, 1.0, 0.5));
        for _ in 0..20 {
            step(&mut player, &InputIntent::still(0.0), &world);
        }
        assert_eq!(player.walk_distance, 0.0);
        assert!(player.camera_sway < 1e-3);
    }

    #[test]
    fn a_flight_does_not_count_as_walking() {
        let world = TestBlocks::default();
        let mut player = flying_player();
        player.flying = true;
        for _ in 0..10 {
            step(&mut player, &InputIntent::walking(0.0), &world);
        }
        assert_eq!(player.walk_distance, 0.0);
        assert!(player.fov_modifier > 1.0, "flying widens the view");
    }

    #[test]
    fn sprinting_converges_to_the_wider_field_of_view() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.5, 1.0, 0.5));
        let sprint = InputIntent {
            sprint: true,
            ..InputIntent::walking(0.0)
        };
        for _ in 0..30 {
            step(&mut player, &sprint, &world);
        }
        assert!(
            (player.fov_modifier - 1.15).abs() < 0.01,
            "{}",
            player.fov_modifier
        );
    }

    /// MC-69459: the server's `Entity Properties` without the sprint
    /// modifier (its answer to a `Stop Sprinting`) leaves a sprinting player
    /// at walking speed until the sprint starts again; GrimAC predicts it.
    #[test]
    fn the_server_can_take_the_sprint_modifier_away() {
        let (world, mut player) = settled_on_stone();
        let intent = sprint_intent();
        step(&mut player, &intent, &world);
        step(&mut player, &intent, &world);
        let sprinting_z = player.velocity.z;

        let mut walker = player;
        walker.sprint_modifier = false;
        step(&mut walker, &intent, &world);
        assert!(walker.sprinting, "the sprint itself goes on");
        let mut runner = player;
        step(&mut runner, &intent, &world);
        // On the ground the sprint adds 0.03 * 0.98 to the acceleration.
        let gap = runner.velocity.z - walker.velocity.z;
        assert!(
            (gap - 0.0294 * f64::from(super::GROUND_FRICTION) * 0.6).abs() < 1e-4,
            "{gap}"
        );
        assert!(sprinting_z > 0.0);
    }

    /// After a hit the server stops the sprint it tracks and its metadata
    /// clears the sprint flag (`Entity.isSprinting` reads the data watcher):
    /// with the keys held, the next tick starts the sprint again and puts
    /// the modifier back, so the player keeps the sprint speed.
    #[test]
    fn a_sprint_flag_cleared_by_the_server_starts_again_with_its_modifier() {
        let (world, mut player) = settled_on_stone();
        let intent = sprint_intent();
        step(&mut player, &intent, &world);
        player.sprinting = false;
        player.sprint_modifier = false;
        step(&mut player, &intent, &world);
        assert!(player.sprinting && player.sprint_modifier);
    }

    fn sprint_intent() -> InputIntent {
        InputIntent {
            sprint: true,
            ..InputIntent::walking(0.0)
        }
    }

    #[test]
    fn a_hungry_player_cannot_sprint_and_loses_a_running_sprint() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(0.5, 1.0, 0.5));
        for _ in 0..5 {
            step(&mut player, &sprint_intent(), &world);
        }
        assert!(player.sprinting);

        player.well_fed = false;
        step(&mut player, &sprint_intent(), &world);
        assert!(!player.sprinting, "food at 6 or less ends the sprint");
        for _ in 0..5 {
            step(&mut player, &sprint_intent(), &world);
        }
        assert!(!player.sprinting, "and it does not start again");

        // The ability to fly lifts the hunger rule (MCP `|| allowFlying`).
        player.allow_flying = true;
        step(&mut player, &sprint_intent(), &world);
        assert!(player.sprinting);
    }

    #[test]
    fn blindness_stops_a_sprint_from_starting_but_not_a_running_one() {
        let world = flat_world();
        let mut blind = Player::new(DVec3::new(0.5, 1.0, 0.5));
        blind.blinded = true;
        for _ in 0..5 {
            step(&mut blind, &sprint_intent(), &world);
        }
        assert!(!blind.sprinting);

        let mut runner = Player::new(DVec3::new(0.5, 1.0, 0.5));
        for _ in 0..5 {
            step(&mut runner, &sprint_intent(), &world);
        }
        runner.blinded = true;
        step(&mut runner, &sprint_intent(), &world);
        assert!(runner.sprinting);
    }

    #[test]
    fn jump_boost_adds_a_tenth_per_level_to_the_jump() {
        let world = flat_world();
        let jump = |level: u8| {
            let mut player = Player::new(DVec3::new(0.5, 1.0, 0.5));
            for _ in 0..3 {
                step(&mut player, &InputIntent::still(0.0), &world);
            }
            player.jump_boost = level;
            let before = player.position.y;
            step(&mut player, &jump_intent(true), &world);
            player.position.y - before
        };
        assert!(jump(2) > jump(0) + 0.15, "{} vs {}", jump(2), jump(0));
    }

    #[test]
    fn the_movement_speed_attribute_scales_the_walk() {
        let world = flat_world();
        let distance = |speed: f64| {
            let mut player = Player::new(DVec3::new(0.5, 1.0, 0.5));
            player.movement_speed = speed;
            for _ in 0..20 {
                step(&mut player, &InputIntent::walking(0.0), &world);
            }
            player.position.z - 0.5
        };
        let ratio = distance(0.14) / distance(0.1);
        assert!((ratio - 1.4).abs() < 0.02, "{ratio}");
    }

    /// A stone floor at y = 10 and a stone wall at z = 1 with a ladder on
    /// its north face, from y = 11 to y = 30.
    fn ladder_wall(ladder: BlockState) -> TestBlocks {
        let mut blocks = Vec::new();
        for x in -2..3 {
            for z in -3..3 {
                blocks.push((x, 10, z, BlockState::new(1, 0)));
            }
        }
        for y in 11..31 {
            blocks.push((0, y, 1, BlockState::new(1, 0)));
            blocks.push((0, y, 0, ladder));
        }
        TestBlocks::with(&blocks)
    }

    /// A ladder facing north (metadata 2) hangs on the wall south of it.
    const LADDER: BlockState = BlockState::new(65, 2);

    /// MCP `EntityLivingBase.moveEntityWithHeading` (lines 1625-1650): a
    /// player that walks into the wall on a ladder gets `motionY = 0.2`, which
    /// gravity turns into a climb of `(0.2 - 0.08) * 0.98` blocks per tick.
    #[test]
    fn walking_into_a_ladder_climbs_it() {
        for climbable in [LADDER, BlockState::new(106, 0)] {
            let world = ladder_wall(climbable);
            let mut player = Player::new(DVec3::new(0.5, 11.0, 0.5));
            let intent = InputIntent::walking(0.0);
            for _ in 0..20 {
                step(&mut player, &intent, &world);
            }
            let before = player.position.y;
            step(&mut player, &intent, &world);
            let climb = player.position.y - before;
            assert!(
                (climb - 0.1176).abs() < 1e-6,
                "{climbable:?}: climbed {climb} in one tick"
            );
        }
    }

    /// The fall speed on a ladder is capped at 0.15 blocks per tick.
    #[test]
    fn a_ladder_slows_the_fall() {
        let world = ladder_wall(LADDER);
        let mut player = Player::new(DVec3::new(0.5, 30.0, 0.5));
        let mut previous = player.position.y;
        for _ in 0..60 {
            step(&mut player, &InputIntent::still(0.0), &world);
            assert!(previous - player.position.y <= LADDER_SPEED + 1e-9);
            previous = player.position.y;
        }
        assert!(player.position.y < 29.0, "the player still slides down");
    }

    /// A sneaking player holds on to the ladder (`motionY` stays at 0).
    #[test]
    fn sneaking_on_a_ladder_holds_the_player() {
        let world = ladder_wall(LADDER);
        let mut player = Player::new(DVec3::new(0.5, 20.0, 0.5));
        let mut intent = InputIntent::still(0.0);
        intent.sneak = true;
        for _ in 0..20 {
            step(&mut player, &intent, &world);
        }
        assert!(
            (player.position.y - 20.0).abs() < 1e-9,
            "{}",
            player.position.y
        );
    }

    /// A floor of `floor` blocks at y = 10 over stone at y = 9.
    fn floor_of(floor: BlockState) -> TestBlocks {
        let mut blocks = Vec::new();
        for x in -4..4 {
            for z in -4..64 {
                blocks.push((x, 9, z, BlockState::new(1, 0)));
                blocks.push((x, 10, z, floor));
            }
        }
        TestBlocks::with(&blocks)
    }

    /// Regression: boats were not solid for the local player (MCP
    /// `World.getCollidingBoundingBoxes` adds `EntityBoat.getCollisionBoundingBox`).
    #[test]
    fn a_player_lands_on_a_boat_and_steps_onto_it() {
        let world = flat_world();
        let boats = [collision::boat_box(DVec3::new(0.5, 1.0, 0.5))];
        let with_boats = collision::WithEntities {
            world: &world,
            boxes: &boats,
        };
        let mut player = Player::new(DVec3::new(0.5, 3.0, 0.5));
        for _ in 0..20 {
            step(&mut player, &InputIntent::still(0.0), &with_boats);
        }
        assert!(player.on_ground);
        assert_eq!(
            player.position.y,
            1.0 + f64::from(0.6_f32),
            "on the boat's top"
        );

        // From the side the boat is stepped onto: it is 0.6F high, exactly
        // the step height `EntityLivingBase` sets (`stepHeight = 0.6F`).
        let mut walker = Player::new(DVec3::new(0.5, 1.0, -2.0));
        let mut highest = walker.position.y;
        for _ in 0..40 {
            step(&mut walker, &InputIntent::walking(0.0), &with_boats);
            highest = highest.max(walker.position.y);
        }
        assert_eq!(highest, 1.0 + f64::from(0.6_f32), "stepped onto the boat");
    }

    /// A border whose east wall is at x = 10.
    fn east_wall_at_ten() -> BorderBounds {
        BorderBounds {
            min_x: -10.0,
            min_z: -100.0,
            max_x: 10.0,
            max_z: 100.0,
        }
    }

    /// Regression: the world border was no wall for the local player
    /// (MCP `World.getCollidingBoundingBoxes` puts stone beyond it).
    #[test]
    fn the_world_border_stops_a_player_inside_it() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(9.0, 1.0, 0.5));
        player.border = Some(east_wall_at_ten());
        for _ in 0..40 {
            step(&mut player, &InputIntent::walking(-90.0), &world);
        }
        assert!(player.collided_horizontally);
        assert_eq!(
            player.bounding_box().max.x,
            10.0,
            "the box rests on the wall"
        );
        assert!(!player.outside_border);
    }

    #[test]
    fn a_player_outside_the_border_is_not_walled_in() {
        let world = flat_world();
        let mut player = Player::new(DVec3::new(12.0, 1.0, 0.5));
        player.border = Some(east_wall_at_ten());
        for _ in 0..20 {
            step(&mut player, &InputIntent::walking(-90.0), &world);
        }
        assert!(player.outside_border);
        assert!(player.position.x > 13.0, "walked on: {}", player.position.x);
        // Walking back in: the wall is no obstacle until the player is a
        // block inside (the narrowed test of an outside player).
        for _ in 0..40 {
            step(&mut player, &InputIntent::walking(90.0), &world);
        }
        assert!(
            player.position.x < 9.0,
            "came back in: {}",
            player.position.x
        );
        assert!(!player.outside_border);
    }

    /// One tick of a player resting on a slime floor and sliding at 0.1.
    fn slime_slide(sneak: bool) -> Player {
        let world = floor_of(BlockState::new(165, 0));
        let mut player = Player::new(DVec3::new(0.5, 11.0, 0.5));
        player.on_ground = true;
        // The motion every resting player has after a tick of gravity.
        player.velocity = DVec3::new(0.0, -0.078_400_001_525_878_9, 0.1);
        let mut intent = InputIntent::still(0.0);
        intent.sneak = sneak;
        step(&mut player, &intent, &world);
        player
    }

    /// Regression: walking on a slime block did not slow the player
    /// (`BlockSlime.onEntityCollidedWithBlock`, called by `Entity.moveEntity`
    /// for the block under a walking entity).
    #[test]
    fn a_slime_block_slows_a_player_walking_on_it() {
        let player = slime_slide(false);
        assert!(player.on_ground);
        // The landing bounced the resting motion back up (0.0784), which
        // `0.4 + |motionY| * 0.2` reads; then the slime friction 0.8F * 0.91F.
        let factor = 0.4 + 0.078_400_001_525_878_9 * 0.2;
        let friction = f64::from(0.8_f32 * super::GROUND_FRICTION);
        assert_eq!(player.velocity.z, 0.1 * factor * friction);
    }

    #[test]
    fn a_sneaking_player_is_not_slowed_by_a_slime_block() {
        let player = slime_slide(true);
        let friction = f64::from(0.8_f32 * super::GROUND_FRICTION);
        assert_eq!(player.velocity.z, 0.1 * friction);
    }

    /// The horizontal motion left after one tick that starts with
    /// `motion_z` at `z` on a soul sand floor.
    fn soul_sand_motion_after_one_tick(z: f64, motion_z: f64) -> f64 {
        let world = floor_of(BlockState::new(88, 0));
        let mut player = Player::new(DVec3::new(0.5, 10.875, z));
        player.on_ground = true;
        player.velocity.z = motion_z;
        step(&mut player, &InputIntent::still(0.0), &world);
        player.velocity.z
    }

    /// MCP `BlockSoulSand.onEntityCollidedWithBlock` (line 29) multiplies the
    /// horizontal motion by 0.4 for every soul sand block the player
    /// overlaps (`Entity.doBlockCollisions` calls it per block), before the
    /// ground friction of the block below.
    #[test]
    fn soul_sand_slows_the_walk_per_block_overlapped() {
        let friction = stone_friction();
        // The box stays inside one soul sand column.
        let one = soul_sand_motion_after_one_tick(0.5, 0.1);
        assert!((one - 0.1 * 0.4 * friction).abs() < 1e-12, "{one}");
        // The box straddles two columns after the move.
        let two = soul_sand_motion_after_one_tick(0.9, 0.1);
        assert!((two - 0.1 * 0.4 * 0.4 * friction).abs() < 1e-12, "{two}");
    }

    #[test]
    fn player_landing_on_soul_sand_rests_at_seven_eighths_and_slows_down() {
        let world = floor_of(BlockState::new(88, 0));
        let mut player = Player::new(DVec3::new(0.5, 11.5, 0.5));
        // Fall until landing
        for _ in 0..10 {
            step(&mut player, &InputIntent::still(0.0), &world);
            if player.on_ground {
                break;
            }
        }
        assert!(player.on_ground, "player must land on soul sand");
        assert!(
            (player.position.y - 10.875).abs() < 1e-6,
            "player rests at Y=10.875, got {}",
            player.position.y
        );

        // Now move: slowdown 0.4 must be applied
        player.velocity.z = 0.1;
        step(&mut player, &InputIntent::still(0.0), &world);
        let friction = stone_friction();
        assert!(
            (player.velocity.z - 0.1 * 0.4 * friction).abs() < 1e-12,
            "velocity was {}",
            player.velocity.z
        );
    }

    #[test]
    fn player_lateral_collisions_with_open_trapdoors_all_facings() {
        // Floor at y=0
        let floor = |blocks: &mut Vec<(i32, i32, i32, BlockState)>| {
            for x in -2..=2 {
                for z in -2..=2 {
                    blocks.push((x, 0, z, BlockState::new(1, 0)));
                }
            }
        };

        // Meta 4: North facing open trapdoor at (0, 1, 0), wall at z in [0.8125, 1.0]
        {
            let mut blocks = Vec::new();
            floor(&mut blocks);
            blocks.push((0, 1, 0, BlockState::new(96, 4)));
            let world = TestBlocks::with(&blocks);
            let mut player = Player::new(DVec3::new(0.5, 1.0, 2.0));
            player.on_ground = true;
            for _ in 0..20 {
                player.velocity.z = -0.2;
                step(&mut player, &InputIntent::still(0.0), &world);
            }
            assert!(
                player.position.z >= 1.29,
                "North trapdoor (meta 4) must block from +Z: got {}",
                player.position.z
            );
        }

        // Meta 5: South facing open trapdoor at (0, 1, 0), wall at z in [0.0, 0.1875]
        {
            let mut blocks = Vec::new();
            floor(&mut blocks);
            blocks.push((0, 1, 0, BlockState::new(96, 5)));
            let world = TestBlocks::with(&blocks);
            let mut player = Player::new(DVec3::new(0.5, 1.0, -1.0));
            player.on_ground = true;
            for _ in 0..20 {
                player.velocity.z = 0.2;
                step(&mut player, &InputIntent::still(0.0), &world);
            }
            assert!(
                player.position.z <= -0.29,
                "South trapdoor (meta 5) must block from -Z: got {}",
                player.position.z
            );
        }

        // Meta 6: West facing open trapdoor at (0, 1, 0), wall at x in [0.8125, 1.0]
        {
            let mut blocks = Vec::new();
            floor(&mut blocks);
            blocks.push((0, 1, 0, BlockState::new(96, 6)));
            let world = TestBlocks::with(&blocks);
            let mut player = Player::new(DVec3::new(2.0, 1.0, 0.5));
            player.on_ground = true;
            for _ in 0..20 {
                player.velocity.x = -0.2;
                step(&mut player, &InputIntent::still(0.0), &world);
            }
            assert!(
                player.position.x >= 1.29,
                "West trapdoor (meta 6) must block from +X: got {}",
                player.position.x
            );
        }

        // Meta 7: East facing open trapdoor at (0, 1, 0), wall at x in [0.0, 0.1875]
        {
            let mut blocks = Vec::new();
            floor(&mut blocks);
            blocks.push((0, 1, 0, BlockState::new(96, 7)));
            let world = TestBlocks::with(&blocks);
            let mut player = Player::new(DVec3::new(-1.0, 1.0, 0.5));
            player.on_ground = true;
            for _ in 0..20 {
                player.velocity.x = 0.2;
                step(&mut player, &InputIntent::still(0.0), &world);
            }
            assert!(
                player.position.x <= -0.29,
                "East trapdoor (meta 7) must block from -X: got {}",
                player.position.x
            );
        }
    }

    #[test]
    fn player_vertical_collisions_with_closed_trapdoors() {
        // Meta 0: bottom closed trapdoor at (0, 0, 0), y in [0.0, 0.1875]
        {
            let world = TestBlocks::with(&[(0, 0, 0, BlockState::new(96, 0))]);
            let mut player = Player::new(DVec3::new(0.5, 1.0, 0.5));
            for _ in 0..10 {
                step(&mut player, &InputIntent::still(0.0), &world);
                if player.on_ground {
                    break;
                }
            }
            assert!(player.on_ground);
            assert!(
                (player.position.y - 0.1875).abs() < 1e-6,
                "player lands on bottom trapdoor at y=0.1875, got {}",
                player.position.y
            );
        }

        // Meta 8: top closed trapdoor at (0, 0, 0), y in [0.8125, 1.0]
        {
            let world = TestBlocks::with(&[(0, 0, 0, BlockState::new(96, 8))]);
            let mut player = Player::new(DVec3::new(0.5, 2.0, 0.5));
            for _ in 0..15 {
                step(&mut player, &InputIntent::still(0.0), &world);
                if player.on_ground {
                    break;
                }
            }
            assert!(player.on_ground);
            assert!(
                (player.position.y - 1.0).abs() < 1e-6,
                "player lands on top trapdoor at y=1.0, got {}",
                player.position.y
            );
        }

        // Jumping into ceiling trapdoor: top trapdoor at (0, 2, 0), y in [2.8125, 3.0]
        {
            let world = TestBlocks::with(&[
                (0, 0, 0, BlockState::new(1, 0)),
                (0, 2, 0, BlockState::new(96, 8)),
            ]);
            let mut player = Player::new(DVec3::new(0.5, 1.0, 0.5));
            player.on_ground = true;
            // Jump with upward velocity
            let mut intent = InputIntent::still(0.0);
            intent.jump = true;
            for _ in 0..10 {
                step(&mut player, &intent, &world);
                // Player head (y + 1.8) cannot exceed 2.8125 => y <= 1.0125
                assert!(
                    player.position.y <= 1.0125 + 1e-6,
                    "player head must hit bottom of ceiling trapdoor at 2.8125, got y={}",
                    player.position.y
                );
            }
        }
    }

    #[test]
    fn player_entering_cauldron_cannot_walk_out() {
        let world = TestBlocks::with(&[(0, 0, 0, BlockState::new(118, 0))]);
        let mut player = Player::new(DVec3::new(0.5, 1.5, 0.5));
        // Fall into cauldron
        for _ in 0..15 {
            step(&mut player, &InputIntent::still(0.0), &world);
            if player.on_ground {
                break;
            }
        }
        assert!(player.on_ground, "player lands in cauldron");
        assert!(
            (player.position.y - 0.3125).abs() < 1e-6,
            "player rests on cauldron floor at y=0.3125, got {}",
            player.position.y
        );

        // Try walking in +X direction: wall height is 1.0 - 0.3125 = 0.6875 > STEP_HEIGHT (0.6)
        // Walking alone cannot step over 0.6875 wall
        for _ in 0..20 {
            player.velocity.x = 0.2;
            step(&mut player, &InputIntent::still(0.0), &world);
        }
        // Player radius is 0.3, wall is at x=0.875..1.0, player is blocked at x <= 0.875 - 0.3 = 0.575
        assert!(
            player.position.x <= 0.575 + 1e-6,
            "player cannot walk out of cauldron without jumping, got x={}",
            player.position.x
        );
        assert!(
            (player.position.y - 0.3125).abs() < 1e-6,
            "player remains on cauldron floor, got y={}",
            player.position.y
        );
    }

    #[test]
    fn player_in_hopper_can_step_out_and_collides_with_exterior() {
        let mut blocks = Vec::new();
        // Stone floor at y = 10
        for x in -5..=5 {
            blocks.push((x, 10, 0, BlockState::new(1, 0)));
        }
        // Hopper at (0, 11, 0) sitting on the floor
        blocks.push((0, 11, 0, BlockState::new(154, 0)));
        // Adjacent raised blocks at (1..=5, 11, 0) flush with hopper top
        for x in 1..=5 {
            blocks.push((x, 11, 0, BlockState::new(1, 0)));
        }
        let world = TestBlocks::with(&blocks);

        // 1. Player lands inside hopper basin: floor is at y = 11.0 + 0.625 = 11.625
        let mut player = Player::new(DVec3::new(0.5, 12.5, 0.5));
        for _ in 0..15 {
            step(&mut player, &InputIntent::still(0.0), &world);
            if player.on_ground {
                break;
            }
        }
        assert!(player.on_ground, "player lands in hopper");
        assert!(
            (player.position.y - 11.625).abs() < 1e-6,
            "player rests on hopper floor at y=11.625, got {}",
            player.position.y
        );

        // Hopper wall height is 12.0 - 11.625 = 0.375 <= STEP_HEIGHT (0.6).
        // Walking in +X direction steps up over the wall and onto the adjacent blocks at y=12.0
        for _ in 0..20 {
            player.velocity.x = 0.2;
            step(&mut player, &InputIntent::still(0.0), &world);
        }
        assert!(
            player.position.x > 1.0,
            "player can step out of hopper over 0.375 wall: got x={}",
            player.position.x
        );
        assert!(
            (player.position.y - 12.0).abs() < 1e-6,
            "player stepped onto the top of the adjacent block at y=12.0: got y={}",
            player.position.y
        );

        // 2. Exterior collision: player outside walking on floor at y=10 (feet at y=11.0) into hopper
        let mut player_outside = Player::new(DVec3::new(-2.0, 11.0, 0.5));
        player_outside.on_ground = true;
        for _ in 0..20 {
            player_outside.velocity.x = 0.2;
            step(&mut player_outside, &InputIntent::still(0.0), &world);
        }
        // Hopper west wall is at x=0.0..0.125, player radius is 0.3 => player stopped at x <= -0.3
        // Wall height is 1.0 > 0.6, so player cannot step up.
        assert!(
            player_outside.position.x <= -0.29,
            "hopper exterior (1.0 high) blocks player walking from outside, got x={}",
            player_outside.position.x
        );
        assert!(
            (player_outside.position.y - 11.0).abs() < 1e-6,
            "player remains on floor at y=11.0, got y={}",
            player_outside.position.y
        );
    }

    /// MCP `BlockWeb.onEntityCollidedWithBlock` and `Entity.moveEntity`
    /// (line 602): the move after touching a cobweb is scaled by
    /// `(0.25, 0.05, 0.25)` and the motion is cleared.
    #[test]
    fn a_cobweb_nearly_stops_the_player() {
        let mut blocks = Vec::new();
        for y in 11..20 {
            blocks.push((0, y, 0, BlockState::new(30, 0)));
        }
        let world = TestBlocks::with(&blocks);
        let mut player = Player::new(DVec3::new(0.5, 15.0, 0.5));
        step(&mut player, &InputIntent::still(0.0), &world);
        assert!(player.in_web, "touching the web sets the flag");
        let mut previous = player.position.y;
        for _ in 0..20 {
            step(&mut player, &InputIntent::still(0.0), &world);
            let fall = previous - player.position.y;
            // Each tick only moves 5 % of one tick of gravity.
            assert!(fall < 0.005, "fell {fall} in one tick");
            previous = player.position.y;
        }
    }

    /// A pool of `liquid` from y = 11 to y = 20 over a stone floor at
    /// y = 10, walled in at |x| = 4 and z = -4 / z = 40.
    fn pool(liquid: BlockState) -> TestBlocks {
        let mut blocks = Vec::new();
        for x in -4_i32..=4 {
            for z in -4..=40 {
                blocks.push((x, 10, z, BlockState::new(1, 0)));
                for y in 11..=20 {
                    let wall = x.abs() == 4 || z == -4 || z == 40;
                    let block = if wall { BlockState::new(1, 0) } else { liquid };
                    blocks.push((x, y, z, block));
                }
            }
        }
        TestBlocks::with(&blocks)
    }

    const WATER: BlockState = BlockState::new(9, 0);
    const LAVA: BlockState = BlockState::new(11, 0);

    /// The horizontal distance per tick once the speed settled in `world`.
    fn settled_distance(world: &TestBlocks, start: DVec3, intent: InputIntent) -> (f64, Player) {
        let mut player = Player::new(start);
        for _ in 0..60 {
            step(&mut player, &intent, world);
        }
        let before = player.position.z;
        step(&mut player, &intent, world);
        (player.position.z - before, player)
    }

    /// MCP `EntityLivingBase.moveEntityWithHeading` (lines 1690-1716): in
    /// water the acceleration is 0.02 and the friction 0.8, so a swimmer
    /// covers `0.98 * 0.02 / (1 - 0.8)` blocks per tick.
    #[test]
    fn swimming_follows_the_water_friction() {
        // The swimmer walks on the bottom: the water branch applies on the
        // ground too.
        let intent = InputIntent::walking(0.0);
        let (distance, player) = settled_distance(&pool(WATER), DVec3::new(0.5, 11.0, 0.5), intent);
        assert!(player.in_water);
        let acceleration = 0.98 * f64::from(0.02_f32);
        let friction = f64::from(0.8_f32);
        let expected = acceleration / (1.0 - friction);
        assert!(
            (distance - expected).abs() < 1e-6,
            "expected {expected}, got {distance}"
        );
    }

    /// In lava the friction is 0.5 (MCP `EntityLivingBase.java:1720-1726`).
    #[test]
    fn lava_is_slower_than_water() {
        let mut intent = InputIntent::walking(0.0);
        intent.jump = true;
        let (distance, _) = settled_distance(&pool(LAVA), DVec3::new(0.5, 15.0, 0.5), intent);
        let expected = 0.98 * f64::from(0.02_f32) / 0.5;
        assert!(
            (distance - expected).abs() < 1e-6,
            "expected {expected}, got {distance}"
        );
    }

    /// Without input a player sinks, at most `0.02 / (1 - 0.8)` per tick.
    #[test]
    fn a_still_player_sinks_slowly_in_water() {
        let world = pool(WATER);
        let mut player = Player::new(DVec3::new(0.5, 18.0, 0.5));
        let mut previous = player.position.y;
        for _ in 0..30 {
            step(&mut player, &InputIntent::still(0.0), &world);
            let fall = previous - player.position.y;
            assert!(fall <= 0.1 + 1e-9, "sank {fall} in one tick");
            previous = player.position.y;
        }
        assert!(player.position.y < 17.0, "the player sank");
    }

    /// Jumping in water adds 0.04 to the vertical motion every tick
    /// (MCP `EntityLivingBase.updateAITick`, line 1578), which floats the
    /// player up.
    #[test]
    fn jumping_in_water_swims_up() {
        let world = pool(WATER);
        let mut player = Player::new(DVec3::new(0.5, 12.0, 0.5));
        let mut intent = InputIntent::still(0.0);
        intent.jump = true;
        for _ in 0..40 {
            step(&mut player, &intent, &world);
        }
        assert!(player.position.y > 15.0, "rose to {}", player.position.y);
    }

    /// MCP `BlockLiquid.getFlowVector` (line 150) pushes towards the
    /// neighbours with a higher level, i.e. downstream, by 0.014 per tick
    /// (`World.handleMaterialAcceleration`, line 2125).
    #[test]
    fn flowing_water_pushes_the_player_downstream() {
        let world = stream();
        let mut player = Player::new(DVec3::new(0.5, 11.0, 3.5));
        step(&mut player, &InputIntent::still(0.0), &world);
        assert!(player.in_water);
        assert!(
            player.velocity.z > 0.0,
            "pushed downstream: {}",
            player.velocity.z
        );
        assert!(player.velocity.x.abs() < 1e-12);
    }

    /// A one-block-wide stream on a stone floor at y = 10: the water at
    /// y = 11 flows towards +Z, its level growing by one per block.
    fn stream() -> TestBlocks {
        let mut blocks = Vec::new();
        for z in -2..=12 {
            for x in -2..=2 {
                blocks.push((x, 10, z, BlockState::new(1, 0)));
            }
            let level = (z.clamp(0, 7)) as u8;
            blocks.push((0, 11, z, BlockState::new(8, level)));
        }
        TestBlocks::with(&blocks)
    }

    /// Regression: a player that starts the tick above the stream and falls
    /// into it is pushed by the current during the move, MCP
    /// `EntityLivingBase.updateFallState` (line 226). Without that second
    /// check the client lags 0.014 behind GrimAC's simulation on every tick
    /// it re-enters a shallow current.
    #[test]
    fn falling_into_a_current_is_pushed_during_the_move() {
        let world = stream();
        // Feet at 12: the scanned box starts at 12.401, above the water.
        let mut player = Player::new(DVec3::new(0.5, 12.0, 3.5));
        player.velocity.y = -0.5;
        step(&mut player, &InputIntent::still(0.0), &world);
        assert!(player.in_water, "the move ends in the water");
        // The push, then the air friction of the land branch.
        let expected = 0.014 * GROUND_FRICTION;
        assert!(
            (player.velocity.z - expected).abs() < 1e-15,
            "pushed once during the move: {}",
            player.velocity.z
        );
        assert!(player.step_facts.splash_velocity.is_some());
        // The water clears the fall distance, then `Entity.updateFallState`
        // counts this move's drop.
        assert_eq!(player.fall_distance, 0.5);
    }

    /// A player already in the water at the start of the tick is pushed
    /// once, not a second time during the move.
    #[test]
    fn a_swimmer_is_pushed_once_per_tick() {
        let world = stream();
        let mut player = Player::new(DVec3::new(0.5, 11.0, 3.5));
        player.on_ground = true;
        player.in_water = true;
        step(&mut player, &InputIntent::still(0.0), &world);
        let expected = 0.014 * f64::from(WATER_FRICTION);
        assert!(
            (player.velocity.z - expected).abs() < 1e-15,
            "{}",
            player.velocity.z
        );
    }

    /// MCP `EntityPlayer.isPushedByWater` (line 2299): a flying player is in
    /// the water, but the current leaves it alone.
    #[test]
    fn the_current_does_not_push_a_flying_player() {
        let world = stream();
        let mut player = Player::new(DVec3::new(0.5, 11.2, 3.5));
        player.allow_flying = true;
        player.flying = true;
        step(&mut player, &InputIntent::still(0.0), &world);
        assert!(player.in_water);
        assert_eq!(player.velocity.z, 0.0);
    }

    /// MCP `Entity.onEntityUpdate` checks the water for a spectator too, so
    /// the jump key swims it up like anyone else (`updateAITick`).
    #[test]
    fn a_spectator_in_water_is_in_water() {
        let world = stream();
        let mut player = Player::new(DVec3::new(0.5, 11.2, 3.5));
        player.allow_flying = true;
        player.no_clip = true;
        step(&mut player, &InputIntent::still(0.0), &world);
        assert!(player.in_water);
    }

    /// A swimmer against a bank level with the water surface is lifted out
    /// with `motionY = 0.3` (MCP `EntityLivingBase.java:1712-1715`).
    #[test]
    fn swimming_into_a_bank_climbs_out() {
        let mut blocks = Vec::new();
        for x in -3..=3 {
            for z in -3..=10 {
                blocks.push((x, 10, z, BlockState::new(1, 0)));
                for y in 11..=20 {
                    // Water up to the top of y = 20 for z < 5, a bank above.
                    let block = if z < 5 { WATER } else { BlockState::new(1, 0) };
                    blocks.push((x, y, z, block));
                }
            }
        }
        let world = TestBlocks::with(&blocks);
        let mut player = Player::new(DVec3::new(0.5, 19.0, 0.5));
        let mut intent = InputIntent::walking(0.0);
        intent.jump = true;
        let mut on_the_bank = false;
        for _ in 0..200 {
            step(&mut player, &intent, &world);
            on_the_bank |= player.position.y >= 21.0 && player.position.z > 5.0;
        }
        assert!(on_the_bank, "the swimmer never left the water");
    }

    /// MCP `EntityLivingBase.moveEntityWithHeading` (lines 1694-1704): each
    /// Depth Strider level moves the water friction and acceleration a third
    /// of the way towards the land values, halved in the air.
    #[test]
    fn depth_strider_speeds_up_the_swimmer() {
        let intent = InputIntent::walking(0.0);
        let distance = |level: u8| {
            let world = pool(WATER);
            let mut player = Player::new(DVec3::new(0.5, 11.0, 0.5));
            player.depth_strider = level;
            for _ in 0..60 {
                step(&mut player, &intent, &world);
            }
            let before = player.position.z;
            step(&mut player, &intent, &world);
            player.position.z - before
        };
        let plain = distance(0);
        let (one, two, three) = (distance(1), distance(2), distance(3));
        assert!(
            plain < one && one < two && two < three,
            "{plain} {one} {two} {three}"
        );
        // A level above 3 counts as 3.
        assert!((distance(7) - three).abs() < 1e-12);
    }

    /// A Depth Strider III player at the bottom of the pool, walking, settled
    /// (phase E.6, scenario `e3` of the reference run).
    fn settled_wader() -> (TestBlocks, Player) {
        let world = pool(WATER);
        let mut player = Player::new(DVec3::new(0.5, 11.0, 0.5));
        player.depth_strider = 3;
        let walk = InputIntent::walking(0.0);
        for _ in 0..60 {
            step(&mut player, &walk, &world);
        }
        assert!(player.in_water && player.on_ground && !player.sprinting);
        (world, player)
    }

    /// Phase E.6: the first sprint tick in water with Depth Strider III already
    /// has the sprint factor. Reference run (vanilla 1.8.9, `e3`): `mz` goes
    /// from 0.117859 (walking) to 0.133911468 on the first sprint tick; the
    /// cached factor gave 0.117859 again.
    #[test]
    fn the_first_sprint_tick_in_water_with_depth_strider_uses_the_sprint_factor() {
        let (world, mut player) = settled_wader();
        let walking = player.velocity.z;
        assert!((walking - 0.117_859).abs() < 1e-6, "{walking}");
        let mut intent = InputIntent::walking(0.0);
        intent.sprint = true;
        step(&mut player, &intent, &world);
        assert!(player.sprinting && player.in_water && player.on_ground);

        // Float arithmetic of `EntityLivingBase.moveEntityWithHeading`:
        // friction 0.8 -> 0.54600006, acceleration 0.02 -> `getAIMoveSpeed()`.
        let friction = f64::from(0.546_000_06_f32);
        let live_speed = f64::from((WALK_SPEED * (1.0 + SPRINT_SPEED_BONUS)) as f32);
        // The motion is damped after the acceleration is added.
        let expected = (walking + INPUT_DAMPING * live_speed) * friction;
        assert!(
            (player.velocity.z - expected).abs() < 1e-9,
            "expected {expected}, got {}",
            player.velocity.z
        );
        assert!(
            (player.velocity.z - 0.133_911_468).abs() < 1e-6,
            "{}",
            player.velocity.z
        );
        assert!(
            (player.velocity.z - walking).abs() > 0.01,
            "the old, late result"
        );
    }

    /// Walking in water with Depth Strider III keeps its behaviour: the
    /// acceleration is the plain movement speed (reference `swim_walk`).
    #[test]
    fn walking_in_water_with_depth_strider_is_unchanged_by_the_sprint_fix() {
        let (world, mut player) = settled_wader();
        let before = player.velocity.z;
        step(&mut player, &InputIntent::walking(0.0), &world);
        assert!(
            (player.velocity.z - before).abs() < 1e-6,
            "still at its steady speed"
        );
        // Steady state: acceleration * friction / (1 - friction), float constants.
        let friction = f64::from(0.546_000_06_f32);
        let acceleration = INPUT_DAMPING * f64::from(WALK_SPEED as f32);
        let steady = acceleration * friction / (1.0 - friction);
        assert!(
            (player.velocity.z - steady).abs() < 1e-6,
            "{} vs {steady}",
            player.velocity.z
        );
    }

    /// A flying creative player is not slowed by the water branch
    /// (`EntityPlayer.moveEntityWithHeading` handles the flight first).
    #[test]
    fn flying_ignores_the_water_friction() {
        let world = pool(WATER);
        let mut player = Player::new(DVec3::new(0.5, 15.0, 0.5));
        player.allow_flying = true;
        player.flying = true;
        let intent = InputIntent::walking(0.0);
        for _ in 0..40 {
            step(&mut player, &intent, &world);
        }
        let before = player.position.z;
        step(&mut player, &intent, &world);
        assert!(
            player.position.z - before > 0.3,
            "{}",
            player.position.z - before
        );
    }
}

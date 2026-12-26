// SPDX-License-Identifier: MIT OR Apache-2.0

//! Fog parity (P7g): the colour and the falloff every pass fades by.
//!
//! One pure model, ported from MCP `EntityRenderer.updateFogColor` (colour)
//! and `EntityRenderer.setupFog` (mode and range), feeds the terrain, entity,
//! cloud and sky shaders through the same three numbers `(start, end,
//! density)`; `fog.wgsl` turns them into a blend amount. The medium at the eye
//! (`ActiveRenderInfo.getBlockAtEntityViewpoint`) and the potion effects come
//! from the game thread as a [`FogContext`].
//!
//! Not modelled: `cloudFog` (the eye inside a cloud) and anaglyph. Aqua
//! Affinity has no part in the fog of the reference.

use crate::RenderEnvironment;

/// Longest fog distance in blocks: the far plane of the camera is 512.
const MAX_FAR_PLANE: f32 = 500.0;
/// `WorldProvider.getVoidFogYFactor` for a non-flat world: fog turns black
/// as the eye sinks toward `y = 0`, fully dark at `y = 1 / 0.03125 = 32`.
const VOID_FOG_Y_FACTOR: f32 = 0.031_25;
/// The same factor for a superflat world: the fog only darkens below `y = 1`,
/// so a player on the flat ground (around `y = 5`) sees the plain fog colour.
const FLAT_VOID_FOG_Y_FACTOR: f32 = 1.0;
/// Exponential density in water (`setupFog`, no Respiration).
const WATER_DENSITY: f32 = 0.1;
/// What each level of Respiration takes from [`WATER_DENSITY`].
const RESPIRATION_CLEARING: f32 = 0.03;
/// What each level of Respiration adds to the colour of the water.
const RESPIRATION_LIFT: f32 = 0.2;
/// The share of each channel a darkening boss leaves
/// (`EntityRenderer`, `bossColorModifier`).
const BOSS_TINT: [f32; 3] = [0.7, 0.6, 0.6];
/// Exponential density in water while water breathing.
const WATER_BREATHING_DENSITY: f32 = 0.01;
/// Exponential density in lava.
const LAVA_DENSITY: f32 = 2.0;
/// Ticks of blindness left from which the fog opens up again.
const BLINDNESS_FADE_TICKS: u32 = 20;
/// Fog distance of full blindness in blocks.
const BLINDNESS_DISTANCE: f32 = 5.0;
/// Light brightness table floor in the Nether (`WorldProviderHell`).
const NETHER_AMBIENT: f32 = 0.1;

/// Vanilla's start of the terrain fog as a fraction of the far distance
/// (`EntityRenderer.setupFog`: `farPlaneDistance * 0.75`).
pub const VANILLA_FOG_START: f32 = 0.75;
/// A fog that never shows: the start is farther than any visible distance.
const NO_FOG: FogMode = FogMode::Linear {
    start: 1.0e6,
    end: 2.0e6,
};

/// How the distance fog of the air is measured (OptiFine's "Fog").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FogKind {
    /// Fog by depth along the view direction, as the fixed-function pipeline
    /// of the reference does.
    Fast,
    /// Fog by the true distance to the eye (`NV_fog_distance`), which does not
    /// move when the view turns.
    #[default]
    Fancy,
    /// No distance fog in air; the fog of water, lava and Blindness stays.
    Off,
}

/// The user's fog choices that shape the falloff.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogSettings {
    /// How the fog distance is measured, or whether there is none.
    pub kind: FogKind,
    /// Where the terrain fog starts, as a fraction of its end distance
    /// (OptiFine's "Fog Start"; vanilla is [`VANILLA_FOG_START`]).
    pub start: f32,
}

impl FogSettings {
    /// The look of the reference with the true-distance fog this renderer
    /// had before the option existed.
    pub const DEFAULT: Self = Self {
        kind: FogKind::Fancy,
        start: VANILLA_FOG_START,
    };

    /// Whether the shaders measure the fog by depth instead of distance.
    #[must_use]
    pub fn planar(self) -> bool {
        self.kind == FogKind::Fast
    }
}

impl Default for FogSettings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// What the eye is inside of (`ActiveRenderInfo.getBlockAtEntityViewpoint`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FogMedium {
    /// Air, or any non-liquid block.
    #[default]
    Air,
    /// Water (`Material.water`).
    Water,
    /// Lava (`Material.lava`).
    Lava,
}

/// The camera-side inputs of the fog that the world and the potion effects
/// decide, published by the game thread each tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogContext {
    /// The medium at the eye.
    pub medium: FogMedium,
    /// Ticks of Blindness left, `None` without the effect.
    pub blindness_ticks: Option<u32>,
    /// Ticks of Night Vision left, `None` without the effect.
    pub night_vision_ticks: Option<u32>,
    /// Water Breathing is active (clears the underwater fog).
    pub water_breathing: bool,
    /// The level of Respiration worn, `0` without it.
    pub respiration: u8,
    /// How far a Wither darkens the world, `0.0..=1.0`, interpolated between
    /// ticks by the caller (`bossColorModifier`).
    pub boss_darkness: f32,
    /// Eye height in blocks, for the darkening toward the void.
    pub eye_y: f32,
    /// `World.getLightBrightness` at the eye in `0.0..=1.0`, smoothed over
    /// ticks by the caller (the `fogColor1` of the reference). Caves get a
    /// darker fog.
    pub light_brightness: f32,
}

impl FogContext {
    /// An eye in open air at full light, with no effects.
    pub const DEFAULT: Self = Self {
        medium: FogMedium::Air,
        blindness_ticks: None,
        night_vision_ticks: None,
        water_breathing: false,
        respiration: 0,
        boss_darkness: 0.0,
        eye_y: 64.0,
        light_brightness: 1.0,
    };
}

impl Default for FogContext {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How the fog amount grows with the distance from the eye.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FogMode {
    /// `GL_LINEAR`: none up to `start`, complete at `end` (blocks).
    Linear {
        /// Distance where the fog begins.
        start: f32,
        /// Distance where the fog is complete.
        end: f32,
    },
    /// `GL_EXP`: `1 - exp(-density * distance)`.
    Exp {
        /// Falloff per block.
        density: f32,
    },
}

impl FogMode {
    /// The `(start, end, density)` triple the shaders read; a density above
    /// zero selects the exponential branch of `fog_amount` in `fog.wgsl`.
    #[must_use]
    pub fn uniform(self) -> [f32; 3] {
        match self {
            Self::Linear { start, end } => [start, end, 0.0],
            Self::Exp { density } => [0.0, 1.0, density],
        }
    }
}

/// The fog of one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogParams {
    /// Fog colour, which is also the clear colour.
    pub color: [f32; 3],
    /// The falloff of the world passes (`setupFog(0)`).
    pub world: FogMode,
    /// The falloff of the sky dome (`setupFog(-1)`), which reaches the
    /// horizon sooner.
    pub sky: FogMode,
    /// The shaders measure the fog by depth along the view instead of the
    /// distance to the eye ([`FogKind::Fast`]).
    pub planar: bool,
}

impl FogParams {
    /// The fog for `environment`, starting from `base_color`: the provider
    /// fog after the sunrise tint, the sky mix and the weather dimming
    /// (`SkyState`), which the medium, the light and the effects then adjust.
    #[must_use]
    pub fn new(base_color: [f32; 3], environment: &RenderEnvironment) -> Self {
        Self {
            color: final_color(base_color, environment),
            world: mode(environment, false),
            sky: mode(environment, true),
            planar: environment.fog_settings.planar(),
        }
    }
}

/// The farthest distance fog reaches in blocks (`EntityRenderer.farPlaneDistance`),
/// capped inside the camera far plane.
#[must_use]
pub fn far_plane(view_distance: u8) -> f32 {
    (f32::from(view_distance) * 16.0).clamp(1.0, MAX_FAR_PLANE)
}

/// The sky pass's far clip distance in blocks (OptiFine's
/// `EntityRenderer.clipDistance`): twice the far plane, at least 173 blocks
/// so the custom sky cube (half-size 100) stays whole, and 256 in the End.
///
/// The far plane there is the view distance scaled by the fog choice (0.95
/// for Fancy, 0.83 for Fast). The clip hides the void plane near the horizon,
/// where the sky behind it, a custom sky in particular, shows instead.
#[must_use]
pub fn sky_clip_distance(environment: &RenderEnvironment) -> f32 {
    /// Smallest clip distance (`clipDistance < 173`).
    const MIN_CLIP: f32 = 173.0;
    /// The End's fixed clip distance.
    const END_CLIP: f32 = 256.0;
    if environment.dimension == 1 {
        return END_CLIP;
    }
    let scale = match environment.fog_settings.kind {
        FogKind::Fancy => 0.95,
        FogKind::Fast => 0.83,
        FogKind::Off => 1.0,
    };
    (f32::from(environment.view_distance) * 16.0 * scale * 2.0).max(MIN_CLIP)
}

/// `setupFog`: the falloff of the medium, the effects or the dimension.
/// `sky` selects the `setupFog(-1)` variant used for the dome.
fn mode(environment: &RenderEnvironment, sky: bool) -> FogMode {
    let context = &environment.fog;
    let far = far_plane(environment.view_distance);
    if let Some(ticks) = context.blindness_ticks {
        let reach = if ticks < BLINDNESS_FADE_TICKS {
            let progress = 1.0 - ticks as f32 / BLINDNESS_FADE_TICKS as f32;
            BLINDNESS_DISTANCE + (far - BLINDNESS_DISTANCE) * progress
        } else {
            BLINDNESS_DISTANCE
        };
        return if sky {
            FogMode::Linear {
                start: 0.0,
                end: reach * 0.8,
            }
        } else {
            FogMode::Linear {
                start: reach * 0.25,
                end: reach,
            }
        };
    }
    let air_fog = environment.fog_settings;
    match context.medium {
        FogMedium::Water => FogMode::Exp {
            density: if context.water_breathing {
                WATER_BREATHING_DENSITY
            } else {
                // Vanilla stops at level 3; a higher one from a server
                // must not turn the density negative.
                (WATER_DENSITY - f32::from(context.respiration) * RESPIRATION_CLEARING).max(0.0)
            },
        },
        FogMedium::Lava => FogMode::Exp {
            density: LAVA_DENSITY,
        },
        FogMedium::Air if air_fog.kind == FogKind::Off => NO_FOG,
        FogMedium::Air if matches!(environment.dimension, -1 | 1) => {
            // `doesXZShowFog`: the Nether and the End close in.
            FogMode::Linear {
                start: far * 0.05,
                end: far.min(192.0) * 0.5,
            }
        }
        FogMedium::Air if sky => FogMode::Linear {
            start: 0.0,
            end: far,
        },
        FogMedium::Air => FogMode::Linear {
            start: far * air_fog.start,
            end: far,
        },
    }
}

/// The part of `updateFogColor` after the weather dimming: the liquid colour,
/// the eye light, the void, Blindness, the boss and Night Vision.
fn final_color(base: [f32; 3], environment: &RenderEnvironment) -> [f32; 3] {
    let context = &environment.fog;
    let liquid = match context.medium {
        FogMedium::Water => environment.colors.underwater,
        FogMedium::Lava => environment.colors.underlava,
        FogMedium::Air => None,
    };
    let mut color = match context.medium {
        _ if liquid.is_some() => liquid.unwrap_or(base),
        FogMedium::Air => base,
        FogMedium::Water => {
            let mut lift = f32::from(context.respiration) * RESPIRATION_LIFT;
            if context.water_breathing {
                lift = lift * 0.3 + 0.6;
            }
            [0.02 + lift, 0.02 + lift, 0.2 + lift]
        }
        FogMedium::Lava => [0.6, 0.1, 0.0],
    };

    let view = f32::from(environment.view_distance) / 32.0;
    let light = context.light_brightness * (1.0 - view) + view;
    color = color.map(|channel| channel * light);

    let void = void_factor(context, environment.flat_world);
    if void < 1.0 {
        color = color.map(|channel| channel * void * void);
    }
    color = boss_darkened(color, context.boss_darkness);
    if let Some(ticks) = context.night_vision_ticks {
        color = night_vision(
            color,
            night_vision_brightness(ticks, environment.partial_tick),
        );
    }
    color
}

/// A fog or light colour under a boss that darkens the world, `darkness` in
/// `0.0..=1.0`.
#[must_use]
pub(crate) fn boss_darkened(color: [f32; 3], darkness: f32) -> [f32; 3] {
    std::array::from_fn(|channel| color[channel] * (1.0 - darkness + BOSS_TINT[channel] * darkness))
}

/// The `d1` of `updateFogColor`: the eye height times the void fog factor of
/// the world type (over 32 in a normal world, the height itself in a flat
/// one), forced to `0` by Blindness until its last second, clamped at zero.
fn void_factor(context: &FogContext, flat_world: bool) -> f32 {
    let scale = if flat_world {
        FLAT_VOID_FOG_Y_FACTOR
    } else {
        VOID_FOG_Y_FACTOR
    };
    let mut factor = context.eye_y * scale;
    if let Some(ticks) = context.blindness_ticks {
        factor = if ticks < BLINDNESS_FADE_TICKS {
            factor * (1.0 - ticks as f32 / BLINDNESS_FADE_TICKS as f32)
        } else {
            0.0
        };
    }
    factor.max(0.0)
}

/// `EntityRenderer.getNightVisionBrightness`: steady, then flashing for the
/// last ten seconds.
#[must_use]
pub fn night_vision_brightness(ticks: u32, partial_tick: f32) -> f32 {
    if ticks > 200 {
        1.0
    } else {
        0.7 + ((ticks as f32 - partial_tick) * std::f32::consts::PI * 0.2).sin() * 0.3
    }
}

/// Scales the fog toward its brightest colour: the strongest channel reaches
/// `1.0` at full `brightness`. A black channel stays black (the reference
/// divides by zero there and ends with `NaN`).
fn night_vision(color: [f32; 3], brightness: f32) -> [f32; 3] {
    let scale = color
        .iter()
        .filter(|channel| **channel > 0.0)
        .map(|channel| 1.0 / channel)
        .fold(f32::INFINITY, f32::min);
    if !scale.is_finite() {
        return color;
    }
    color.map(|channel| channel * (1.0 - brightness) + channel * scale * brightness)
}

/// `World.getLightBrightness` at the eye from the block and sky light stored
/// at its block, as `World.getLight(pos, true)` reads them: the sky light
/// lowered by the time of day, then the brighter channel through the
/// `lightBrightnessTable`. Rain is ignored (the game thread does not know the
/// weather), which makes a rainy day look slightly brighter than vanilla.
#[must_use]
pub fn light_brightness(block_light: u8, sky_light: u8, dimension: i8, world_time: i64) -> f32 {
    let subtracted = crate::sky::skylight_subtracted(world_time);
    let level = sky_light
        .saturating_sub(subtracted)
        .max(block_light)
        .min(15);
    let ambient = if dimension == -1 { NETHER_AMBIENT } else { 0.0 };
    let dark = 1.0 - f32::from(level) / 15.0;
    (1.0 - dark) / (dark * 3.0 + 1.0) * (1.0 - ambient) + ambient
}

#[cfg(test)]
mod tests;

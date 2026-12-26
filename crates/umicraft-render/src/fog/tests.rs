// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tests of the fog model against the reference formulas.

use super::*;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn env(fog: FogContext) -> RenderEnvironment {
    RenderEnvironment {
        fog,
        ..RenderEnvironment::DEFAULT
    }
}

const BASE: [f32; 3] = [0.6, 0.7, 0.9];

#[test]
fn plain_fog_is_linear_from_three_quarters_of_the_far_plane() {
    // Eight chunks: 128 blocks.
    let fog = FogParams::new(BASE, &RenderEnvironment::DEFAULT);
    assert_eq!(
        fog.world,
        FogMode::Linear {
            start: 96.0,
            end: 128.0
        }
    );
    assert_eq!(
        fog.sky,
        FogMode::Linear {
            start: 0.0,
            end: 128.0
        }
    );
}

#[test]
fn the_far_plane_is_capped_inside_the_camera() {
    assert_eq!(far_plane(32), 500.0);
    assert_eq!(far_plane(0), 1.0);
    assert_eq!(far_plane(255), 500.0);
}

#[test]
fn the_plain_colour_follows_the_view_distance_light_mix() {
    // Full light at eight chunks leaves the colour unchanged.
    let fog = FogParams::new(BASE, &RenderEnvironment::DEFAULT);
    assert!(near(fog.color[0], 0.6) && near(fog.color[2], 0.9));
    // A dark eye dims it to the `view / 32` floor (0.25 at eight chunks).
    let dark = FogParams::new(
        BASE,
        &env(FogContext {
            light_brightness: 0.0,
            ..FogContext::DEFAULT
        }),
    );
    assert!(near(dark.color[0], 0.6 * 0.25));
}

#[test]
fn water_uses_exponential_fog_and_the_deep_blue() {
    let water = env(FogContext {
        medium: FogMedium::Water,
        ..FogContext::DEFAULT
    });
    let fog = FogParams::new(BASE, &water);
    assert_eq!(fog.world, FogMode::Exp { density: 0.1 });
    assert_eq!(fog.sky, FogMode::Exp { density: 0.1 });
    assert!(near(fog.color[0], 0.02) && near(fog.color[2], 0.2));
}

#[test]
fn water_breathing_thins_and_lightens_the_water() {
    let water = env(FogContext {
        medium: FogMedium::Water,
        water_breathing: true,
        ..FogContext::DEFAULT
    });
    let fog = FogParams::new(BASE, &water);
    assert_eq!(fog.world, FogMode::Exp { density: 0.01 });
    assert!(near(fog.color[0], 0.62) && near(fog.color[2], 0.8));
}

#[test]
fn respiration_clears_and_lightens_the_water() {
    let water = |respiration, water_breathing| {
        let context = FogContext {
            medium: FogMedium::Water,
            respiration,
            water_breathing,
            ..FogContext::DEFAULT
        };
        FogParams::new(BASE, &env(context))
    };
    let FogMode::Exp { density } = water(3, false).world else {
        panic!("water is exponential");
    };
    assert!(near(density, 0.01));
    assert!(near(water(3, false).color[0], 0.62));
    // With Water Breathing the potion sets the density.
    let both = water(3, true);
    assert_eq!(both.world, FogMode::Exp { density: 0.01 });
    assert!(near(both.color[0], 0.02 + 0.6 * 0.3 + 0.6));
    // A level no vanilla helmet has never thickens the other way.
    assert_eq!(water(200, false).world, FogMode::Exp { density: 0.0 });
}

#[test]
fn a_boss_dims_the_fog_and_leaves_it_reddish() {
    let fog = |boss_darkness| {
        let context = FogContext {
            boss_darkness,
            ..FogContext::DEFAULT
        };
        FogParams::new(BASE, &env(context)).color
    };
    let (plain, half, full) = (fog(0.0), fog(0.5), fog(1.0));
    assert!(near(full[0], plain[0] * 0.7) && near(full[2], plain[2] * 0.6));
    assert!(near(half[1], plain[1] * 0.8));
}

#[test]
fn lava_is_dense_and_orange() {
    let lava = env(FogContext {
        medium: FogMedium::Lava,
        ..FogContext::DEFAULT
    });
    let fog = FogParams::new(BASE, &lava);
    assert_eq!(fog.world, FogMode::Exp { density: 2.0 });
    assert!(near(fog.color[0], 0.6) && near(fog.color[1], 0.1) && fog.color[2] == 0.0);
}

#[test]
fn blindness_closes_the_fog_to_five_blocks_and_opens_it_in_the_last_second() {
    let blind = |ticks| {
        FogParams::new(
            BASE,
            &env(FogContext {
                blindness_ticks: Some(ticks),
                ..FogContext::DEFAULT
            }),
        )
    };
    assert_eq!(
        blind(100).world,
        FogMode::Linear {
            start: 1.25,
            end: 5.0
        }
    );
    assert_eq!(
        blind(100).sky,
        FogMode::Linear {
            start: 0.0,
            end: 4.0
        }
    );
    // Halfway through the last second the reach is halfway to the far plane.
    let FogMode::Linear { end, .. } = blind(10).world else {
        panic!("linear");
    };
    assert!(near(end, 5.0 + (128.0 - 5.0) * 0.5));
    // The colour is black while blind, and returns with the fog.
    assert_eq!(blind(100).color, [0.0; 3]);
    assert!(blind(10).color[0] > 0.0);
}

#[test]
fn the_void_darkens_the_fog_below_y_32() {
    let at = |eye_y| {
        FogParams::new(
            BASE,
            &env(FogContext {
                eye_y,
                ..FogContext::DEFAULT
            }),
        )
        .color[0]
    };
    assert!(near(at(32.0), 0.6));
    assert!(near(at(16.0), 0.6 * 0.25));
    assert!(near(at(-5.0), 0.0));
}

#[test]
fn a_flat_world_keeps_its_fog_colour_on_the_ground_instead_of_going_black() {
    // The bug: on a superflat ground (eye around y = 5) the void fog factor of
    // a normal world, 1/32, took the fog to 2 % of its colour, a black horizon.
    let at = |flat_world, eye_y| {
        FogParams::new(
            BASE,
            &RenderEnvironment {
                flat_world,
                ..env(FogContext {
                    eye_y,
                    ..FogContext::DEFAULT
                })
            },
        )
        .color[0]
    };
    assert!(
        at(false, 5.0) < 0.6 * 0.05,
        "a normal world is nearly black"
    );
    assert!(near(at(true, 5.0), 0.6), "a flat one is not darkened");
    // Below y = 1 even a flat world darkens toward the void.
    assert!(near(at(true, 0.5), 0.6 * 0.25));
    assert!(near(at(true, -1.0), 0.0));
}

#[test]
fn the_nether_and_the_end_close_the_fog_in() {
    for dimension in [-1, 1] {
        let fog = FogParams::new(
            BASE,
            &RenderEnvironment {
                dimension,
                ..RenderEnvironment::DEFAULT
            },
        );
        assert_eq!(
            fog.world,
            FogMode::Linear {
                start: 6.4,
                end: 64.0
            }
        );
        assert_eq!(fog.sky, fog.world, "the override covers the sky pass too");
    }
}

#[test]
fn the_end_fog_range_is_capped_at_192() {
    let fog = FogParams::new(
        BASE,
        &RenderEnvironment {
            dimension: 1,
            view_distance: 32,
            ..RenderEnvironment::DEFAULT
        },
    );
    assert_eq!(
        fog.world,
        FogMode::Linear {
            start: 25.0,
            end: 96.0
        }
    );
}

#[test]
fn night_vision_brightens_toward_the_strongest_channel() {
    let fog = FogParams::new(
        [0.2, 0.1, 0.4],
        &env(FogContext {
            night_vision_ticks: Some(1_000),
            ..FogContext::DEFAULT
        }),
    );
    assert!(near(fog.color[2], 1.0));
    assert!(near(fog.color[0], 0.5));
}

#[test]
fn night_vision_flashes_in_the_last_ten_seconds_and_keeps_black() {
    assert_eq!(night_vision_brightness(201, 0.0), 1.0);
    assert!(near(
        night_vision_brightness(5, 0.0),
        0.7 + 0.3 * (1.0f32 * std::f32::consts::PI).sin()
    ));
    assert_eq!(night_vision([0.0; 3], 1.0), [0.0; 3]);
}

#[test]
fn the_eye_light_follows_the_reference_brightness_table() {
    // Full light by day (noon subtracts nothing), a dark cave, and the
    // 1.8 table value for level 7.
    assert!(near(light_brightness(0, 15, 0, 6_000), 1.0));
    assert!(near(light_brightness(0, 0, 0, 6_000), 0.0));
    let dark = 1.0 - 7.0 / 15.0;
    assert!(near(
        light_brightness(7, 0, 0, 6_000),
        (1.0 - dark) / (dark * 3.0 + 1.0)
    ));
    // At night the open sky is no longer full light; the Nether never
    // drops below its ambient.
    assert!(light_brightness(0, 15, 0, 18_000) < 0.2);
    assert!(near(light_brightness(0, 0, -1, 6_000), 0.1));
}

#[test]
fn the_shader_triple_marks_the_exponential_mode_by_its_density() {
    assert_eq!(
        FogMode::Linear {
            start: 1.0,
            end: 2.0
        }
        .uniform(),
        [1.0, 2.0, 0.0]
    );
    assert_eq!(FogMode::Exp { density: 0.1 }.uniform()[2], 0.1);
}

#[test]
fn fog_wgsl_is_valid() {
    let module = naga::front::wgsl::parse_str(&format!(
        "{}\n@fragment fn fs() -> @location(0) vec4<f32> {{ return vec4<f32>(fog_amount(1.0, 0.0, 2.0, 0.0)); }}",
        include_str!("../fog.wgsl")
    ))
    .expect("the shader parses");
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .expect("the shader validates");
}

#[test]
fn the_fog_of_the_largest_render_distance_ends_inside_the_far_plane() {
    // 32 chunks is 512 blocks: fog must end before the camera far plane clips
    // the terrain, or the clipped edge would show.
    assert_eq!(far_plane(32), MAX_FAR_PLANE);
    assert!(far_plane(32) < crate::camera::FAR);
}

fn with_settings(kind: FogKind, start: f32) -> RenderEnvironment {
    RenderEnvironment {
        fog_settings: FogSettings { kind, start },
        ..RenderEnvironment::DEFAULT
    }
}

#[test]
fn the_fog_start_scales_the_terrain_fog_only() {
    let fog = FogParams::new(BASE, &with_settings(FogKind::Fast, 0.4));
    assert_eq!(
        fog.world,
        FogMode::Linear {
            start: 51.2,
            end: 128.0
        }
    );
    // The dome keeps its own range.
    assert_eq!(
        fog.sky,
        FogMode::Linear {
            start: 0.0,
            end: 128.0
        }
    );
}

#[test]
fn the_fog_start_leaves_the_nether_range_alone() {
    let mut environment = with_settings(FogKind::Fancy, 0.2);
    environment.dimension = -1;
    assert_eq!(
        FogParams::new(BASE, &environment).world,
        FogMode::Linear {
            start: 6.4,
            end: 64.0
        }
    );
}

#[test]
fn only_fast_measures_the_fog_by_depth() {
    assert!(FogParams::new(BASE, &with_settings(FogKind::Fast, 0.8)).planar);
    assert!(!FogParams::new(BASE, &with_settings(FogKind::Fancy, 0.8)).planar);
    assert!(!FogParams::new(BASE, &RenderEnvironment::DEFAULT).planar);
}

#[test]
fn fog_off_shows_no_fog_in_air_but_keeps_the_liquids_and_blindness() {
    let off = with_settings(FogKind::Off, 0.8);
    for dimension in [0, -1, 1] {
        let fog = FogParams::new(BASE, &RenderEnvironment { dimension, ..off });
        for mode in [fog.world, fog.sky] {
            let FogMode::Linear { start, .. } = mode else {
                panic!("air fog is linear");
            };
            assert!(start > MAX_FAR_PLANE * 100.0);
        }
    }
    let water = RenderEnvironment {
        fog: FogContext {
            medium: FogMedium::Water,
            ..FogContext::DEFAULT
        },
        ..off
    };
    assert_eq!(
        FogParams::new(BASE, &water).world,
        FogMode::Exp { density: 0.1 }
    );
    let blind = RenderEnvironment {
        fog: FogContext {
            blindness_ticks: Some(100),
            ..FogContext::DEFAULT
        },
        ..off
    };
    assert_eq!(
        FogParams::new(BASE, &blind).world,
        FogMode::Linear {
            start: 1.25,
            end: 5.0
        }
    );
}

#[test]
fn liquid_palettes_replace_the_underwater_and_underlava_colours() {
    let colors = crate::ColorOverrides {
        underwater: Some([0.4, 0.5, 0.6]),
        underlava: Some([0.9, 0.8, 0.7]),
        ..crate::ColorOverrides::default()
    };
    let color = |medium| {
        let environment = RenderEnvironment {
            colors,
            fog: FogContext {
                medium,
                ..FogContext::DEFAULT
            },
            view_distance: 32,
            ..RenderEnvironment::DEFAULT
        };
        FogParams::new([0.0; 3], &environment).color
    };
    assert_eq!(color(FogMedium::Water), [0.4, 0.5, 0.6]);
    assert_eq!(color(FogMedium::Lava), [0.9, 0.8, 0.7]);
    assert_eq!(color(FogMedium::Air), [0.0; 3]);
}

#[test]
fn the_sky_is_clipped_where_the_reference_clips_it() {
    // The bug: the sky had the world's 512-block far plane, so the void plane
    // reached the horizon and hid a custom sky that OptiFine shows there.
    let with = |view_distance, kind, dimension| {
        sky_clip_distance(&RenderEnvironment {
            view_distance,
            dimension,
            fog_settings: FogSettings {
                kind,
                ..FogSettings::DEFAULT
            },
            ..RenderEnvironment::DEFAULT
        })
    };
    assert!(near(with(8, FogKind::Fast, 0), 8.0 * 16.0 * 0.83 * 2.0));
    assert!(near(with(12, FogKind::Fancy, 0), 12.0 * 16.0 * 0.95 * 2.0));
    assert!(near(with(32, FogKind::Off, 0), 1024.0));
    assert!(near(with(2, FogKind::Fast, 0), 173.0));
    assert!(near(with(32, FogKind::Fast, 1), 256.0));
}

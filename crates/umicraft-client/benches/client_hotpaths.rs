// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reproducible Criterion benchmarks for client hot paths identified in the
//! technical audit:
//! - Entity CPU meshing (`entity_render::mesh_entities` on 64 mixed mobs)
//! - HUD state cloning and immediate-mode draw list generation (`HudState::clone` + `HudCache::draw`)
//! - Rolling frametime percentile and 1% / 0.1% low FPS computation (`FrameDistribution::of`)

use std::collections::HashMap;
use std::hint::black_box;
use std::time::{Duration, Instant};

use criterion::{criterion_group, criterion_main, Criterion};
use glam::{DVec3, Vec3};
use umicraft_client::debug::metrics::{FrameDistribution, InputLatencyMetrics};
use umicraft_client::game::{AtomicLookSlot, Look};
use umicraft_client::hud::cache::HudCache;
use umicraft_client::input::{InputState, InputUpdate};
use umicraft_client::resources::ui_font;
use umicraft_client::scene::dynamic_lights::{DynamicLightCollector, OffFastFancy};
use umicraft_client::scene::entity::{
    mesh_entities, mesh_entities_into, mesh_entities_with_skins, MemorySkins, SkinLayerSettings,
};
use umicraft_game::entity::{
    EntityFlags, EntityId, EntityKind, EntityRecord, EntityRenderSnapshot,
};
use umicraft_game::view::ViewEffects;
use umicraft_game::RenderState;
use umicraft_mesh::Vertex;
use umicraft_model::entity::SkinVoxels;
use umicraft_render::{
    ChatLineView, ChatRunView, HudSheets, HudState, LayerSet, TabEntryView, TabListView,
};
use umicraft_ui::DrawList;

fn sample_entities(count: usize) -> Vec<EntityRenderSnapshot> {
    let kinds = [
        EntityKind::Player,
        EntityKind::Zombie,
        EntityKind::Skeleton,
        EntityKind::Creeper,
        EntityKind::Spider,
        EntityKind::Cow,
        EntityKind::Pig,
        EntityKind::Chicken,
    ];
    (0..count)
        .map(|i| {
            let pos = DVec3::new((i % 8) as f64 * 3.0, 64.0, (i / 8) as f64 * 3.0);
            let mut record = EntityRecord::new(
                EntityId(i as i32 + 1),
                kinds[i % kinds.len()],
                pos,
                (i as f32 * 25.0) % 360.0,
                10.0,
            );
            record.previous_position = pos;
            let mut snapshot = record.frame_data().interpolate(1.0, DVec3::ZERO);
            snapshot.limb_swing = i as f32 * 0.8;
            snapshot.limb_swing_amount = 0.65;
            snapshot
        })
        .collect()
}

fn populated_hud_state() -> HudState {
    let now = Instant::now();
    let chat: Vec<ChatLineView> = (0..50)
        .map(|i| ChatLineView {
            runs: vec![
                ChatRunView {
                    text: format!("<Player{i}> "),
                    color: [255, 255, 255],
                    ..ChatRunView::default()
                },
                ChatRunView {
                    text: format!("Benchmark chat message number {i} with multiple words"),
                    color: [170, 255, 170],
                    ..ChatRunView::default()
                },
            ],
            received: now,
        })
        .collect();
    let entries: Vec<TabEntryView> = (0..40)
        .map(|i| TabEntryView {
            uuid: i as u128 + 1,
            name: vec![ChatRunView {
                text: format!("Player_{i:02}"),
                color: [255, 255, 255],
                ..ChatRunView::default()
            }],
            ping: 42,
            spectator: false,
            score: Some(i),
            has_skin: false,
            skin_url: None,
            face: None,
            upside_down: false,
            hearts: None,
        })
        .collect();
    HudState {
        health: 18.0,
        food: 19.0,
        armor: 15.0,
        level: 27,
        chat,
        tab_list: Some(TabListView {
            header: None,
            footer: None,
            entries,
            value_style: None,
            show_heads: true,
        }),
        show_tab_list: true,
        now: Some(now),
        ..HudState::default()
    }
}

fn bench_entity_meshing(criterion: &mut Criterion) {
    let entities = sample_entities(64);
    criterion.bench_function("client/mesh_64_entities", |bencher| {
        bencher.iter(|| {
            let batches = mesh_entities(black_box(&entities));
            let total_verts: usize = batches.values().map(Vec::len).sum();
            black_box(total_verts)
        });
    });
    criterion.bench_function("client/mesh_64_entities_pooled", |bencher| {
        let mut pool = HashMap::new();
        mesh_entities_into(&entities, &mut pool);
        bencher.iter(|| {
            mesh_entities_into(black_box(&entities), &mut pool);
            let total_verts: usize = pool.values().map(Vec::len).sum();
            black_box(total_verts)
        });
    });
}

fn bench_hud_clone_and_cache(criterion: &mut Criterion) {
    let hud = populated_hud_state();
    let font = ui_font::load();
    let atlas = &font.atlas;
    let sheets = HudSheets::default();
    let mut group = criterion.benchmark_group("client/hud");

    group.bench_function("clone_populated_hud_state", |bencher| {
        bencher.iter(|| black_box(black_box(&hud).clone()));
    });

    group.bench_function("double_buffer_unchanged_revision", |bencher| {
        let mut frame_hud = hud.clone();
        let mut frame_rev = 1_u64;
        let world_rev = 1_u64;
        bencher.iter(|| {
            if black_box(world_rev) != frame_rev {
                frame_hud.clone_from(black_box(&hud));
                frame_rev = world_rev;
            }
            frame_hud.chat_open = black_box(false);
            frame_hud.chat_scroll = black_box(0);
            frame_hud.show_tab_list = black_box(false);
            black_box(frame_hud.health)
        });
    });

    group.bench_function("hud_cache_hit_1080p", |bencher| {
        let mut cache = HudCache::default();
        let mut list = DrawList::default();
        cache.draw(&mut list, &hud, (1920, 1080), (atlas, &sheets));
        bencher.iter(|| {
            list.clear();
            cache.draw(&mut list, black_box(&hud), (1920, 1080), (atlas, &sheets));
            black_box(list.commands().len())
        });
    });

    group.bench_function("hud_cache_miss_rebuild_1080p", |bencher| {
        let mut cache = HudCache::default();
        let mut list = DrawList::default();
        let mut varying = hud.clone();
        let mut tick = 0_u8;
        bencher.iter(|| {
            tick = tick.wrapping_add(1);
            varying.selected_slot = tick % 9;
            list.clear();
            cache.draw(
                &mut list,
                black_box(&varying),
                (1920, 1080),
                (atlas, &sheets),
            );
            black_box(list.commands().len())
        });
    });
    group.finish();
}

fn bench_frame_distribution_1000(criterion: &mut Criterion) {
    let samples: Vec<f32> = (0..1_000)
        .map(|i| 4.0 + ((i * 73) % 100) as f32 * 0.05)
        .collect();
    criterion.bench_function("client/frame_distribution_1000_samples", |bencher| {
        bencher.iter(|| black_box(FrameDistribution::of(black_box(&samples))));
    });
}

fn bench_atomic_look_slot(criterion: &mut Criterion) {
    let slot = AtomicLookSlot::default();
    let sample_look = Look {
        view: RenderState {
            position: DVec3::new(12.5, 65.0, -34.2),
            eye: DVec3::new(12.5, 66.62, -34.2),
            orbit_start: Vec3::ZERO,
            yaw: 1.25,
            pitch: -0.35,
            on_ground: true,
            effects: ViewEffects::default(),
        },
        body_pitch: -20.0,
    };
    let mut group = criterion.benchmark_group("client/look_slot");
    group.bench_function("store_and_take_lockfree", |bencher| {
        bencher.iter(|| {
            slot.store(black_box(sample_look));
            black_box(slot.take())
        });
    });
    group.bench_function("idle_poll_lockfree", |bencher| {
        let _ = slot.take();
        bencher.iter(|| black_box(slot.take()));
    });
    group.finish();
}

fn bench_input_queue(criterion: &mut Criterion) {
    let (tx, rx) = crossbeam_channel::bounded::<InputUpdate>(512);
    let sample_update = InputUpdate {
        created_at: Instant::now(),
        state: InputState::default(),
        look_yaw: 0.05,
        look_pitch: -0.02,
        select_slot: Some(2),
        hotbar_keys: [0; 9],
        break_block: true,
        place_block: false,
        pick_block: false,
        drop_item: None,
        toggle_perspective: false,
    };
    let mut group = criterion.benchmark_group("client/input_queue");
    group.bench_function("dedicated_input_send_recv_roundtrip", |bencher| {
        bencher.iter(|| {
            let _ = tx.try_send(black_box(sample_update));
            black_box(rx.try_recv())
        });
    });
    group.bench_function("burst_20_cps_clicks", |bencher| {
        bencher.iter(|| {
            for _ in 0..20 {
                let _ = tx.try_send(black_box(sample_update));
            }
            let mut count = 0;
            while rx.try_recv().is_ok() {
                count += 1;
            }
            black_box(count)
        });
    });
    let latency = InputLatencyMetrics {
        input_processing_us: 42,
        event_queue_latency_us: 15,
        input_to_frame_ms: 1.85,
        presentation_time_ms: 0.18,
    };
    group.bench_function("f3_line_format", |bencher| {
        bencher.iter(|| black_box(latency.f3_line()));
    });
    group.finish();
}

/// A chunk-sized run of quads cycling over `layers` atlas layers.
fn quads_over_layers(quads: u32, layers: u32) -> Vec<Vertex> {
    (0..quads * 4)
        .map(|i| Vertex {
            position: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0; 2],
            layer: i / 4 % layers,
            light: 0,
            tint: 0x00FF_FFFF,
        })
        .collect()
}

/// Smart Animations (F6 phase 3): the layer set of a mesh is built once per
/// upload (about one upload budget of vertices per frame at most) and the sets
/// of the visible chunks are joined when the visible lists change.
/// The per-frame light search over 256 entities, a tenth of them lit, with the
/// list rebuilt every call (the Fancy worst case).
fn bench_dynamic_lights(criterion: &mut Criterion) {
    let mut entities = sample_entities(256);
    for entity in entities.iter_mut().step_by(10) {
        entity.flags = EntityFlags::new(0x01, 0);
    }
    let mut collector = DynamicLightCollector::default();
    let eye = DVec3::new(0.0, 64.0, 0.0);
    let start = Instant::now();
    let mut frame = 0u32;
    criterion.bench_function("dynamic_lights_collect_256_entities", |bencher| {
        bencher.iter(|| {
            frame += 1;
            let now = start + Duration::from_millis(u64::from(frame) * 50);
            black_box(
                collector
                    .update(OffFastFancy::Fancy, now, black_box(&entities), eye, false)
                    .as_slice()
                    .len(),
            )
        });
    });
}

/// The 3D Skin Layers (ADR-0106): the mesh of a skin, built once, and a frame
/// of 20 players within the level of detail, mod off, on and on with the fast
/// render. The skin covers half of every outer layer.
fn bench_skin_layers(criterion: &mut Criterion) {
    let skin: Vec<u8> = (0..64 * 64)
        .flat_map(|pixel| {
            [
                200,
                80,
                40,
                if (pixel % 64 + pixel / 64) % 2 == 0 {
                    255
                } else {
                    0
                },
            ]
        })
        .collect();
    let players: Vec<EntityRenderSnapshot> = (0..20)
        .map(|i| {
            let position = Vec3::new((i % 5) as f32, 0.0, (i / 5) as f32);
            let mut player =
                EntityRenderSnapshot::new(EntityId(i + 1), EntityKind::Player, position);
            player.flags = EntityFlags::new(0, 0x7F);
            player
        })
        .collect();
    let settings = SkinLayerSettings {
        parts: 0x7E,
        first_person_arm: true,
        skulls: true,
        lod_distance: 12.0,
        head_size: 1.15,
        body_size: 1.15,
        fast: false,
    };
    let fast = SkinLayerSettings {
        fast: true,
        ..settings
    };
    let mut group = criterion.benchmark_group("client/skin_layers");
    group.bench_function("build_one_skin", |bencher| {
        bencher.iter(|| SkinVoxels::build(black_box(&skin), false));
    });
    for (name, settings) in [
        ("frame_20_players_off", None),
        ("frame_20_players_on", Some(settings)),
        ("frame_20_players_fast", Some(fast)),
    ] {
        let skins = MemorySkins::new(settings, &skin);
        let mut voxels = HashMap::new();
        group.bench_function(name, |bencher| {
            bencher.iter(|| {
                let camera = Vec3::new(2.0, 1.6, 6.0);
                mesh_entities_with_skins(&mut voxels, black_box(&players), &skins, camera)
            });
        });
    }
    // Every outer pixel opaque: the voxels touch, so fewer faces are left.
    let skins = MemorySkins::new(Some(settings), &vec![255; 64 * 64 * 4]);
    let mut voxels = HashMap::new();
    group.bench_function("frame_20_players_on_solid", |bencher| {
        bencher.iter(|| {
            let camera = Vec3::new(2.0, 1.6, 6.0);
            mesh_entities_with_skins(&mut voxels, black_box(&players), &skins, camera)
        });
    });
    group.finish();
}

fn bench_layer_set(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("client/layer_set");
    // 1 MiB of vertices (the default upload budget of a frame) is 23 831 of 44 bytes.
    let budget = quads_over_layers(23_831 / 4, 40);
    group.bench_function("of_one_upload_budget", |bencher| {
        bencher.iter(|| black_box(LayerSet::of_vertices(&[black_box(&budget)])));
    });
    let sets: Vec<LayerSet> = (0..700)
        .map(|i| LayerSet::of_vertices(&[&quads_over_layers(64, 3 + i % 40)]))
        .collect();
    let mut joined = LayerSet::default();
    group.bench_function("union_700_visible_chunks", |bencher| {
        bencher.iter(|| {
            joined.clear();
            for set in &sets {
                joined.union_with(black_box(set));
            }
            black_box(joined.contains(7))
        });
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_layer_set,
    bench_skin_layers,
    bench_dynamic_lights,
    bench_entity_meshing,
    bench_hud_clone_and_cache,
    bench_frame_distribution_1000,
    bench_atomic_look_slot,
    bench_input_queue
);
criterion_main!(benches);

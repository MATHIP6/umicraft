// SPDX-License-Identifier: MIT OR Apache-2.0

//! The cost of building the F3 text each frame, vanilla and Better F3
//! (ADR-0105), with the heap allocations of one build printed first.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use umicraft_core::profiling::{set_alloc_tracking, AllocSnapshot, CountingAllocator};
use umicraft_game::debug_f3::{
    Column, DebugF3Input, DebugF3Lines, DebugLocation, FrameTimes, Layout, LookedAtBlock,
    ModularLines, Module, PropertyValue, Slot, DEFAULT_COLOR,
};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn input() -> DebugF3Input {
    DebugF3Input {
        fps: 143,
        feet: [-12.34, 64.0, 100.5],
        yaw: 190.0,
        location: Some(DebugLocation {
            biome: "Plains".into(),
            light: 15,
            sky_light: 15,
            block_light: 0,
            local_difficulty: 1.5,
            day: 3,
        }),
        looking_at: Some(LookedAtBlock {
            pos: [-13, 63, 100],
            name: "minecraft:lever".into(),
            properties: vec![
                ("facing".into(), PropertyValue::Text("north".into())),
                ("powered".into(), PropertyValue::Bool(true)),
            ],
        }),
        memory_used: 300 << 20,
        memory_max: 1 << 30,
        display: (854, 480),
        gpu_name: "Test GPU".into(),
        gpu_vendor: "Acme".into(),
        gpu_backend: "Vulkan".into(),
        frames: Some(FrameTimes {
            mean_ms: 6.9,
            p99_ms: 12.3,
            low_1: 71.0,
            low_0_1: 38.0,
        }),
        speed: 4.3,
        dimension: Some(0),
        server_brand: Some("vanilla".into()),
        ping_ms: Some(42),
        ..DebugF3Input::default()
    }
}

/// Every module shown, the extras included: the largest Better F3 screen.
fn layout(vanilla_order: bool) -> Layout {
    Layout {
        slots: Module::ALL.map(|module| Slot {
            module,
            shown: true,
            column: Column::Left,
            label: DEFAULT_COLOR,
            value: DEFAULT_COLOR,
        }),
        vanilla_order,
    }
}

/// Allocations and reallocations of one call.
fn allocations<T>(build: impl Fn() -> T) -> u64 {
    set_alloc_tracking(true);
    let before = AllocSnapshot::now();
    let built = build();
    let delta = AllocSnapshot::now().delta_since(before);
    set_alloc_tracking(false);
    drop(built);
    delta.allocs + delta.reallocs
}

fn bench_debug_f3(c: &mut Criterion) {
    let input = input();
    let (modules, ordered) = (layout(false), layout(true));
    println!(
        "allocations per build: vanilla {}, better {}, better in vanilla order {}",
        allocations(|| DebugF3Lines::build(&input)),
        allocations(|| ModularLines::build(&input, &modules)),
        allocations(|| ModularLines::build(&input, &ordered)),
    );
    c.bench_function("debug_f3/vanilla", |b| {
        b.iter(|| DebugF3Lines::build(black_box(&input)));
    });
    c.bench_function("debug_f3/better", |b| {
        b.iter(|| ModularLines::build(black_box(&input), &modules));
    });
    c.bench_function("debug_f3/better_vanilla_order", |b| {
        b.iter(|| ModularLines::build(black_box(&input), &ordered));
    });
}

criterion_group!(benches, bench_debug_f3);
criterion_main!(benches);

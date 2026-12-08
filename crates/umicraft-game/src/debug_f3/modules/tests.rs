// SPDX-License-Identifier: MIT OR Apache-2.0

use super::*;
use crate::debug_f3::{DebugLocation, FrameTimes, LookedAtBlock, PropertyValue};

fn input() -> DebugF3Input {
    DebugF3Input {
        fps: 60,
        feet: [1.5, 64.0, -2.5],
        location: Some(DebugLocation {
            biome: "Plains".to_owned(),
            light: 12,
            sky_light: 12,
            block_light: 3,
            local_difficulty: 1.5,
            day: 2,
        }),
        looking_at: Some(LookedAtBlock {
            pos: [1, 63, -3],
            name: "minecraft:lever".to_owned(),
            properties: vec![("powered".to_owned(), PropertyValue::Bool(true))],
        }),
        frames: Some(FrameTimes {
            mean_ms: 6.944,
            p99_ms: 12.3,
            low_1: 71.4,
            low_0_1: 38.6,
        }),
        speed: 4.317,
        dimension: Some(-1),
        server_brand: Some("Paper".to_owned()),
        ping_ms: Some(42),
        ..DebugF3Input::default()
    }
}

/// The modules in `Module::ALL` order, those in `shown` on the left.
fn layout(shown: &[Module]) -> Layout {
    Layout {
        slots: Module::ALL.map(|module| Slot {
            module,
            shown: shown.contains(&module),
            column: Column::Left,
            label: DEFAULT_COLOR,
            value: DEFAULT_COLOR,
        }),
        vanilla_order: false,
    }
}

fn left(input: &DebugF3Input, layout: &Layout) -> Vec<String> {
    ModularLines::build(input, layout).lines.left
}

#[test]
fn ids_round_trip() {
    for module in Module::ALL {
        assert_eq!(Module::from_id(module.id()), Some(module));
    }
    assert_eq!(Module::from_id("nope"), None);
}

#[test]
fn vanilla_order_with_the_vanilla_modules_equals_the_vanilla_screen() {
    let vanilla: Vec<Module> = Module::ALL
        .into_iter()
        .filter(|module| !module.is_extra())
        .collect();
    for reduced in [false, true] {
        let input = DebugF3Input {
            dimension: None,
            reduced,
            ..input()
        };
        let mut layout = layout(&vanilla);
        layout.vanilla_order = true;
        let modular = ModularLines::build(&input, &layout);
        assert_eq!(modular.lines, DebugF3Lines::build(&input));
        assert_eq!(modular.left_styles.len(), modular.lines.left.len());
        assert_eq!(modular.right_styles.len(), modular.lines.right.len());
    }
}

#[test]
fn the_new_facts_do_not_touch_the_vanilla_screen() {
    let bare = DebugF3Input {
        frames: None,
        speed: 0.0,
        dimension: None,
        server_brand: None,
        ping_ms: None,
        ..input()
    };
    assert_eq!(DebugF3Lines::build(&input()), DebugF3Lines::build(&bare));
}

#[test]
fn modules_follow_the_order_and_column_of_the_player() {
    let mut layout = layout(&[Module::FpsLows, Module::Speed, Module::Server]);
    layout.slots.reverse();
    assert_eq!(
        left(&input(), &layout),
        [
            "Server: Paper",
            "Ping: 42 ms",
            "Speed: 4.32 blocks/s",
            "1% low: 71 fps",
            "0.1% low: 39 fps",
        ]
    );
    layout.slots[0].column = Column::Right;
    let lines = ModularLines::build(&input(), &layout).lines;
    assert_eq!(lines.right, ["Server: Paper", "Ping: 42 ms"]);
    assert_eq!(lines.left.len(), 3);
}

#[test]
fn the_extra_modules_read_their_facts() {
    let shown = [Module::FrameTime, Module::World, Module::LightDetail];
    let lines = left(&input(), &layout(&shown));
    assert_eq!(lines[0], "Frame time: 6.94 ms avg, 12.30 ms p99");
    assert_eq!(lines[4], "Dimension: Nether");
    assert_eq!(&lines[5..], ["Sky light: 12", "Block light: 3"]);
}

#[test]
fn reduced_debug_info_hides_the_position_in_every_module() {
    let input = DebugF3Input {
        reduced: true,
        ..input()
    };
    let shown = [
        Module::Coordinates,
        Module::Facing,
        Module::Speed,
        Module::World,
        Module::LightDetail,
        Module::TargetedBlock,
    ];
    for vanilla_order in [false, true] {
        let mut layout = layout(&shown);
        layout.vanilla_order = vanilla_order;
        assert_eq!(left(&input, &layout), ["Chunk-relative: 1 0 13"]);
    }
}

#[test]
fn vanilla_order_leaves_no_separator_above_hidden_lines() {
    let mut layout = layout(&[Module::Coordinates, Module::Speed]);
    layout.vanilla_order = true;
    let lines = left(&input(), &layout);
    assert!(lines[0].starts_with("XYZ:"), "{lines:?}");
    assert_eq!(
        lines.last().map(String::as_str),
        Some("Speed: 4.32 blocks/s")
    );
}

#[test]
fn labels_stop_after_the_colon() {
    let mut layout = layout(&[Module::Fps, Module::TargetedBlock]);
    layout.slots[1].value = 0x12_3456;
    let out = ModularLines::build(&input(), &layout);
    let lengths: Vec<usize> = out.left_styles.iter().map(|s| s.label_len).collect();
    // fps, `Looking at:`, the block name, `powered:`.
    assert_eq!(lengths, [0, 11, 0, 8]);
    assert_eq!(out.left_styles[0].value, 0x12_3456);
}

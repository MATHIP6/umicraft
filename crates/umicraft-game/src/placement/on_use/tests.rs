// SPDX-License-Identifier: MIT OR Apache-2.0

use super::super::tests::{at, floor_with, hit, player, stack, top_of_origin, Blocks};
use super::*;
use crate::raycast::{Face, RayHit};

fn use_with(world: &Blocks, hit: &RayHit, item: &ItemStack, yaw: f32) -> Option<Used> {
    use_on_block(
        &PlaceClick {
            world,
            hit,
            item,
            placer: Some(&player(yaw)),
        },
        true,
    )
}

fn changes(used: Option<Used>) -> Vec<(BlockPos, BlockState)> {
    used.and_then(|used| used.placed)
        .map(|placement| placement.changes().collect())
        .unwrap_or_default()
}

/// The answer on the top of the block `(id, meta)` at the origin.
fn on_top_of(id: u16, meta: u8, item: &ItemStack) -> Option<Used> {
    let world = Blocks::with(&[(0, 0, 0, id, meta)]);
    use_with(&world, &top_of_origin(), item, 0.0)
}

#[test]
fn seeds_grow_on_farmland_and_wart_on_soul_sand() {
    for (item, crop, soil) in [(295, 59, 60), (391, 141, 60), (372, 115, 88)] {
        let used = on_top_of(soil, 0, &stack(item, 0));
        assert_eq!(changes(used), vec![at(0, 1, 0, crop, 0)]);
        assert_eq!(used.map(|used| used.held), Some(HeldChange::Shrink));
        assert_eq!(on_top_of(2, 0, &stack(item, 0)), None);
    }
}

#[test]
fn redstone_lies_on_a_solid_top_or_glowstone() {
    let dust = stack(331, 0);
    assert_eq!(changes(on_top_of(1, 0, &dust)), vec![at(0, 1, 0, 55, 0)]);
    assert_eq!(changes(on_top_of(89, 0, &dust)), vec![at(0, 1, 0, 55, 0)]);
    assert_eq!(on_top_of(20, 0, &dust), None);
}

#[test]
fn a_door_is_two_halves_facing_along_the_view() {
    let world = floor_with(&[]);
    // Yaw 0 looks south: metadata 1, hinge on the left.
    let used = use_with(&world, &top_of_origin(), &stack(324, 0), 0.0);
    assert_eq!(changes(used), vec![at(0, 2, 0, 64, 8), at(0, 1, 0, 64, 1)]);
    // Yaw -90 looks east: metadata 0.
    let used = use_with(&world, &top_of_origin(), &stack(431, 0), -90.0);
    assert_eq!(
        changes(used),
        vec![at(0, 2, 0, 197, 8), at(0, 1, 0, 197, 0)]
    );
    // No room for the upper half.
    let low = floor_with(&[(0, 2, 0, 1, 0)]);
    assert_eq!(use_with(&low, &top_of_origin(), &stack(324, 0), 0.0), None);
}

#[test]
fn a_door_hinges_on_the_wall_or_away_from_its_pair() {
    // Looking south, the right hand is to the west (-x).
    let hinge = |extra: &[(i32, i32, i32, u16, u8)]| {
        let world = floor_with(extra);
        let used = use_with(&world, &top_of_origin(), &stack(324, 0), 0.0);
        changes(used)[0].1.metadata()
    };
    assert_eq!(hinge(&[(-1, 1, 0, 1, 0)]), 9);
    assert_eq!(hinge(&[(1, 1, 0, 1, 0)]), 8);
    // A door on the left makes a pair.
    assert_eq!(hinge(&[(1, 1, 0, 64, 1), (1, 2, 0, 64, 8)]), 9);
}

#[test]
fn sugar_cane_needs_water_beside_its_ground() {
    let cane = stack(338, 0);
    assert_eq!(on_top_of(12, 0, &cane), None);
    let shore = Blocks::with(&[(0, 0, 0, 12, 0), (1, 0, 0, 9, 0)]);
    let used = use_with(&shore, &top_of_origin(), &cane, 0.0);
    assert_eq!(changes(used), vec![at(0, 1, 0, 83, 0)]);
}

#[test]
fn a_repeater_faces_the_player() {
    // Looking south, the repeater faces north (2).
    let used = on_top_of(1, 0, &stack(356, 0));
    assert_eq!(changes(used), vec![at(0, 1, 0, 93, 2)]);
}

#[test]
fn cocoa_hangs_on_the_side_of_a_jungle_log() {
    let side = hit((0, 0, 0), Face::South, [0.5, 0.5, 1.0]);
    let beans = stack(351, 3);
    let jungle = Blocks::with(&[(0, 0, 0, 17, 3)]);
    assert_eq!(
        changes(use_with(&jungle, &side, &beans, 0.0)),
        vec![at(0, 0, 1, 127, 2)]
    );
    let oak = Blocks::with(&[(0, 0, 0, 17, 0)]);
    assert_eq!(use_with(&oak, &side, &beans, 0.0), None);
}

/// Regression test: these items also sent the use in the air and did not swing
/// the arm, since only block items were known to answer the click.
#[test]
fn some_items_succeed_and_leave_the_world_to_the_server() {
    // (item, damage, the block it works on, one it does not)
    let cases = [
        (290, 0, (2, 0), (1, 0)),     // hoe
        (323, 0, (1, 0), (37, 0)),    // sign on a flower
        (397, 0, (1, 0), (69, 5)),    // skull on a lever
        (351, 15, (59, 3), (59, 7)),  // bone meal on ripe wheat
        (381, 0, (120, 0), (120, 4)), // ender eye
        (2256, 0, (84, 0), (84, 1)),  // record
        (328, 0, (66, 0), (1, 0)),    // minecart
    ];
    for (id, damage, good, bad) in cases {
        let item = stack(id, damage);
        let used = on_top_of(good.0, good.1, &item);
        assert!(used.is_some_and(|used| used.placed.is_none()), "{id}");
        assert_eq!(on_top_of(bad.0, bad.1, &item), None, "{id}");
    }
    // A bed answers wherever it is used.
    assert_eq!(on_top_of(37, 0, &stack(355, 0)), Some(Used::LEFT_TO_SERVER));
    // A tool does nothing to a block.
    assert_eq!(on_top_of(1, 0, &stack(280, 0)), None);
}

#[test]
fn flint_and_steel_lights_an_empty_cell() {
    let used = on_top_of(1, 0, &stack(259, 0));
    assert_eq!(changes(used), vec![at(0, 1, 0, 51, 0)]);
    assert_eq!(used.map(|used| used.held), Some(HeldChange::Keep));
}

#[test]
fn an_adventure_player_builds_only_on_the_blocks_the_item_lists() {
    let mut cobble = stack(4, 0);
    let allowed = |item: &ItemStack| {
        let world = floor_with(&[]);
        use_on_block(
            &PlaceClick {
                world: &world,
                hit: &top_of_origin(),
                item,
                placer: None,
            },
            false,
        )
        .is_some()
    };
    assert!(!allowed(&cobble));
    for (name, expected) in [("minecraft:stone", true), ("dirt", false)] {
        let list = Nbt::List(vec![Nbt::String(name.into())]);
        let tag = Nbt::Compound(vec![("CanPlaceOn".into(), list)]);
        cobble.nbt = tag.to_root_bytes();
        assert_eq!(allowed(&cobble), expected, "{name}");
    }
}

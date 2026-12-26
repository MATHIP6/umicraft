// SPDX-License-Identifier: MIT OR Apache-2.0

use super::super::tests::{at, stack, Blocks};
use super::*;

/// Looks straight down at the origin from three blocks above.
fn look_down<'a>(world: &'a Blocks, item: &'a ItemStack) -> AirUse<'a, Blocks> {
    AirUse {
        world,
        item,
        eye: DVec3::new(0.5, 3.0, 0.5),
        look: DVec3::NEG_Y,
        allow_edit: true,
        water_vaporizes: false,
    }
}

fn changes(used: Option<Used>) -> Vec<(BlockPos, BlockState)> {
    used.and_then(|used| used.placed)
        .map(|placement| placement.changes().collect())
        .unwrap_or_default()
}

#[test]
fn a_lily_pad_floats_on_a_source() {
    let pad = stack(111, 0);
    let pond = Blocks::with(&[(0, 0, 0, 9, 0)]);
    let used = use_in_air(&look_down(&pond, &pad));
    assert_eq!(changes(used), vec![at(0, 1, 0, 111, 0)]);
    // The ray looks through flowing water, to the stone.
    let stream = Blocks::with(&[(0, 0, 0, 8, 3), (0, -1, 0, 1, 0)]);
    assert_eq!(use_in_air(&look_down(&stream, &pad)), None);
}

#[test]
fn an_empty_bucket_takes_the_source() {
    let mut bucket = stack(325, 0);
    let lava = Blocks::with(&[(0, 0, 0, 11, 0)]);
    let used = use_in_air(&look_down(&lava, &bucket));
    assert_eq!(changes(used), vec![at(0, 0, 0, 0, 0)]);
    // The server puts the full one elsewhere when there is a stack.
    assert_eq!(used.map(|used| used.held), Some(HeldChange::Shrink));
    bucket.stack_size = 1;
    let used = use_in_air(&look_down(&lava, &bucket));
    assert_eq!(used.map(|used| used.held), Some(HeldChange::Replace(327)));
}

#[test]
fn a_full_bucket_pours_beside_the_first_block_with_a_box() {
    let bucket = stack(326, 0);
    let ground = Blocks::with(&[(0, 0, 0, 1, 0), (0, 1, 0, 31, 1)]);
    let used = use_in_air(&look_down(&ground, &bucket));
    // The ray ignores the tall grass, which the water washes away.
    assert_eq!(changes(used), vec![at(0, 1, 0, 8, 0)]);
    assert_eq!(used.map(|used| used.held), Some(HeldChange::Replace(325)));
}

#[test]
fn water_is_lost_in_the_nether() {
    let bucket = stack(326, 0);
    let ground = Blocks::with(&[(0, 0, 0, 87, 0)]);
    let used = use_in_air(&AirUse {
        water_vaporizes: true,
        ..look_down(&ground, &bucket)
    });
    assert_eq!(
        used,
        Some(Used {
            placed: None,
            held: HeldChange::Replace(325)
        })
    );
}

#[test]
fn nothing_happens_out_of_reach_or_in_adventure_mode() {
    let bucket = stack(326, 0);
    let ground = Blocks::with(&[(0, 0, 0, 1, 0)]);
    let far = AirUse {
        eye: DVec3::new(0.5, 6.5, 0.5),
        ..look_down(&ground, &bucket)
    };
    assert_eq!(use_in_air(&far), None);
    let adventure = AirUse {
        allow_edit: false,
        ..look_down(&ground, &bucket)
    };
    assert_eq!(use_in_air(&adventure), None);
}

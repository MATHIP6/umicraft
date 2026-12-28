// SPDX-License-Identifier: MIT OR Apache-2.0

use std::mem::size_of;
use std::sync::Arc;

use umicraft_modapi_sys::{UmiBytes, UmiLookTarget, UmiStr, UMI_TAG_MAIN};

use super::*;
use crate::ffi::{handle_of, host_table};
use crate::manifest::Permissions;
use crate::screen::ScreenSlot;
use crate::ui::shared::HostShared;

fn context_in(shared: &Arc<HostShared>, id: &str, appearance: bool) -> Arc<ModContext> {
    let cx = ModContext::with_shared(
        id.to_owned().try_into().unwrap(),
        Permissions {
            appearance,
            ..Permissions::default()
        },
        Arc::clone(shared),
    );
    cx.finish_init(true);
    cx
}

fn context(appearance: bool) -> Arc<ModContext> {
    context_in(&Arc::default(), "looks", appearance)
}

fn body(flags: u32) -> UmiBodyLook {
    UmiBodyLook {
        size: size_of::<UmiBodyLook>() as u32,
        flags,
        scale: [1.0, 2.0, 1.0],
        opacity: 0.5,
        model: 90,
        model_offset: [0.0, 0.5, 0.0],
    }
}

fn state() -> UmiTagState {
    UmiTagState {
        distance: -1.0,
        opacity: -1.0,
        wall_opacity: -1.0,
        scale: 0.0,
        teams: UMI_TAG_TEAMS_ALWAYS,
    }
}

fn tag(text: &'static str, frame_color: u32) -> UmiTagLook {
    UmiTagLook {
        size: size_of::<UmiTagLook>() as u32,
        frame_color,
        text: UmiStr::from_static(text),
        normal: state(),
        sneaking: state(),
        pointed: state(),
        frame_image: 0,
        frame_flags: 0,
    }
}

#[test]
fn body_values_are_checked_and_unflagged_ones_ignored() {
    let look = BodyLook::from_raw(&body(UMI_LOOK_SCALE | UMI_LOOK_MODEL)).unwrap();
    assert_eq!(look.scale, Some([1.0, 2.0, 1.0]));
    assert_eq!(look.opacity, None);
    assert_eq!(look.model.unwrap().kind, 90);

    let mut raw = body(UMI_LOOK_SCALE);
    raw.scale = [0.0, 1.0, 1.0];
    assert_eq!(BodyLook::from_raw(&raw), None);
    raw.scale = [f32::NAN, 1.0, 1.0];
    assert_eq!(BodyLook::from_raw(&raw), None);
    // Out of range but not flagged: ignored.
    raw.flags = UMI_LOOK_OPACITY;
    assert!(BodyLook::from_raw(&raw).is_some());
    raw.opacity = 1.5;
    assert_eq!(BodyLook::from_raw(&raw), None);

    let mut raw = body(UMI_LOOK_MODEL);
    raw.model = -2;
    assert_eq!(BodyLook::from_raw(&raw), None);
    raw.model = UMI_LOOK_MODEL_PLAYER;
    raw.model_offset = [0.0, 17.0, 0.0];
    assert_eq!(BodyLook::from_raw(&raw), None);
}

#[test]
fn tag_defaults_frame_and_text_limits() {
    let look = TagLook::from_raw(&tag("", 0), b"", None).unwrap();
    assert_eq!(look.frame, None);
    assert_eq!(look.normal, TagState::default());

    let look = TagLook::from_raw(&tag("", 0xFF00_80FF), "§6Gold".as_bytes(), None).unwrap();
    assert_eq!(&*look.text, "§6Gold");
    assert_eq!(look.frame, Some([0.0, 128.0 / 255.0, 1.0, 1.0]));

    assert!(TagLook::from_raw(&tag("", 0), &[0xFF], None).is_none());
    assert!(TagLook::from_raw(&tag("", 0), "a".repeat(257).as_bytes(), None).is_none());
    assert!(TagLook::from_raw(&tag("", 0), "a".repeat(256).as_bytes(), None).is_some());

    let mut raw = tag("", 0);
    raw.normal.distance = 300.0;
    assert!(TagLook::from_raw(&raw, b"", None).is_none());
    raw.normal.distance = 12.0;
    raw.pointed.teams = 4;
    assert!(TagLook::from_raw(&raw, b"", None).is_none());
    raw.pointed.teams = UMI_TAG_TEAMS_HIDE_OWN;
    raw.sneaking.scale = 2.0;
    let look = TagLook::from_raw(&raw, b"", None).unwrap();
    assert_eq!(look.normal.distance, Some(12.0));
    assert_eq!(look.sneaking.scale, Some(2.0));
    assert_eq!(look.pointed.teams, TagTeams::HideOwn);
}

#[test]
fn items_are_empty_or_an_item_with_bounded_nbt() {
    let raw = |item| UmiItemLook {
        size: size_of::<UmiItemLook>() as u32,
        item,
        damage: 3,
        nbt: UmiBytes {
            ptr: core::ptr::null(),
            len: 0,
        },
    };
    assert_eq!(ItemLook::from_raw(&raw(-1), &[]), Some(ItemLook::Empty));
    assert_eq!(ItemLook::from_raw(&raw(-2), &[]), None);
    assert_eq!(
        ItemLook::from_raw(&raw(310), &[10, 0, 0, 0]),
        Some(ItemLook::Item {
            id: 310,
            damage: 3,
            nbt: Some(Arc::from(&[10u8, 0, 0, 0][..]))
        })
    );
    assert_eq!(
        ItemLook::from_raw(&raw(310), &vec![0; MAX_ITEM_NBT_BYTES + 1]),
        None
    );
}

#[test]
fn without_the_permission_or_while_disabled_every_call_is_denied() {
    let cx = context(false);
    let part = || LookPart::Body(Some(BodyLook::default()));
    assert_eq!(
        cx.set_look(LookTarget::Entity(1), part()),
        UmiStatus::DENIED
    );
    assert_eq!(cx.clear_looks(), UmiStatus::DENIED);

    let cx = context(true);
    cx.set_wanted(false);
    assert_eq!(
        cx.set_look(LookTarget::Entity(1), part()),
        UmiStatus::DENIED
    );
}

#[test]
fn a_mod_holds_at_most_its_targets_and_removing_frees_one() {
    let cx = context(true);
    let part = || LookPart::Item(0, Some(ItemLook::Empty));
    for id in 0..MAX_LOOK_TARGETS as i32 {
        assert_eq!(cx.set_look(LookTarget::Entity(id), part()), UmiStatus::OK);
    }
    let extra = LookTarget::Entity(-1);
    assert_eq!(cx.set_look(extra, part()), UmiStatus::BUSY);
    // Changing a known target and removing from an unknown one still work.
    assert_eq!(cx.set_look(LookTarget::Entity(0), part()), UmiStatus::OK);
    assert_eq!(cx.set_look(extra, LookPart::Item(0, None)), UmiStatus::OK);
    // A target whose last part is removed is forgotten.
    assert_eq!(
        cx.set_look(LookTarget::Entity(0), LookPart::Item(0, None)),
        UmiStatus::OK
    );
    assert_eq!(cx.looks.len(), MAX_LOOK_TARGETS - 1);
    assert_eq!(cx.set_look(extra, part()), UmiStatus::OK);
}

#[test]
fn the_table_lays_later_mods_and_ids_over_earlier_mods_and_uuids() {
    let shared = Arc::default();
    let first = context_in(&shared, "first", true);
    let second = context_in(&shared, "second", true);
    let uuid = [7; 16];
    let scaled = BodyLook {
        scale: Some([2.0; 3]),
        ..BodyLook::default()
    };
    let faded = BodyLook {
        opacity: Some(0.5),
        ..BodyLook::default()
    };
    first.set_look(LookTarget::Player(uuid), LookPart::Body(Some(scaled)));
    first.set_look(
        LookTarget::Player(uuid),
        LookPart::Item(4, Some(ItemLook::Empty)),
    );
    second.set_look(LookTarget::Player(uuid), LookPart::Body(Some(faded)));
    first.set_look(LookTarget::Entity(42), LookPart::Item(4, None));
    first.set_look(
        LookTarget::Entity(42),
        LookPart::Item(
            0,
            Some(ItemLook::Item {
                id: 1,
                damage: 0,
                nbt: None,
            }),
        ),
    );

    let mut table = LookTable::default();
    table.rebuild([&*first, &*second].into_iter());
    let look = table.get(42, Some(uuid)).unwrap();
    // The second mod's body replaced the first's, part by part.
    assert_eq!(look.body, Some(faded));
    assert_eq!(look.items[4], Some(ItemLook::Empty));
    assert!(matches!(look.items[0], Some(ItemLook::Item { id: 1, .. })));
    assert_eq!(table.get(42, None).unwrap().body, None);
    assert_eq!(table.get(5, None), None);

    // A disabled mod's looks are kept but left out.
    second.set_wanted(false);
    table.rebuild([&*first, &*second].into_iter());
    assert_eq!(table.get(1, Some(uuid)).unwrap().body, Some(scaled));
    second.set_wanted(true);
    table.rebuild([&*first, &*second].into_iter());
    assert_eq!(table.get(1, Some(uuid)).unwrap().body, Some(faded));
}

#[test]
fn server_compat_mode_holds_an_appearance_mod_off() {
    let cx = context(true);
    assert!(cx.alters_game());
    cx.shared.set_server_compat(true);
    assert!(cx.is_held_by_compat());
    assert_eq!(cx.clear_looks(), UmiStatus::OK);
    assert_eq!(
        cx.set_look(LookTarget::Entity(1), LookPart::Body(None)),
        UmiStatus::DENIED
    );
}

#[test]
fn the_host_functions_read_check_and_store() {
    let cx = context(true);
    let host = host_table();
    let me = handle_of(&cx);
    let target = UmiLookTarget {
        kind: UMI_LOOK_TARGET_PLAYER,
        entity: 0,
        uuid: [1; 16],
    };
    let generation = cx.shared.looks_generation();
    assert_eq!(
        (host.look_body)(me, &target, &body(UMI_LOOK_OPACITY)),
        UmiStatus::OK
    );
    assert_eq!(
        (host.look_tag)(me, &target, UMI_TAG_MAIN, &tag("§cRed", 0)),
        UmiStatus::OK
    );
    assert!(cx.shared.looks_generation() > generation);
    let mut table = LookTable::default();
    table.rebuild([&*cx].into_iter());
    let look = table.get(9, Some([1; 16])).unwrap();
    assert_eq!(look.body.unwrap().opacity, Some(0.5));
    assert_eq!(&*look.tags[0].as_ref().unwrap().text, "§cRed");

    // Null target, unknown kind, unknown slot, a struct of an older size.
    assert_eq!(
        (host.look_body)(me, core::ptr::null(), &body(0)),
        UmiStatus::INVALID_ARGUMENT
    );
    let unknown = UmiLookTarget { kind: 2, ..target };
    assert_eq!(
        (host.look_body)(me, &unknown, &body(0)),
        UmiStatus::INVALID_ARGUMENT
    );
    assert_eq!(
        (host.look_tag)(me, &target, 3, &tag("", 0)),
        UmiStatus::INVALID_ARGUMENT
    );
    let mut small = body(0);
    small.size = 8;
    assert_eq!(
        (host.look_body)(me, &target, &small),
        UmiStatus::INVALID_ARGUMENT
    );
    // A null look removes the part; clear forgets the rest.
    assert_eq!(
        (host.look_body)(me, &target, core::ptr::null()),
        UmiStatus::OK
    );
    assert_eq!((host.look_clear)(me), UmiStatus::OK);
    assert_eq!(cx.looks.len(), 0);
}

#[test]
fn screen_buttons_and_the_world_env_are_checked_and_merged() {
    let cx = context(false);
    let host = host_table();
    let me = handle_of(&cx);
    let s = |text: &'static str| UmiStr {
        ptr: if text.is_empty() {
            core::ptr::null()
        } else {
            text.as_ptr()
        },
        len: text.len(),
    };
    assert_eq!(
        (host.screen_button)(me, 2, s("cosmetics"), s("§6Cosmetics")),
        UmiStatus::OK
    );
    assert_eq!(
        (host.screen_button)(me, 10, s("k"), s("x")),
        UmiStatus::INVALID_ARGUMENT
    );
    assert_eq!(
        (host.screen_button)(me, 0, s(""), s("x")),
        UmiStatus::INVALID_ARGUMENT
    );
    let long = "x".repeat(65);
    assert_eq!(
        cx.set_screen_button(0, "k", &long),
        UmiStatus::INVALID_ARGUMENT
    );
    // The world environment needs `appearance`.
    assert_eq!((host.world_env)(me, 1), UmiStatus::DENIED);
    let mut table = LookTable::default();
    table.rebuild(std::iter::once(&*cx));
    let button = table.screen.button(ScreenSlot::InventoryCosmetics).unwrap();
    assert_eq!((&*button.key, &*button.label), ("cosmetics", "§6Cosmetics"));
    assert_eq!(table.screen.world_env, None);

    let cx = context(true);
    let me = handle_of(&cx);
    assert_eq!((host.world_env)(me, 2), UmiStatus::INVALID_ARGUMENT);
    assert_eq!((host.world_env)(me, 1), UmiStatus::OK);
    table.rebuild(std::iter::once(&*cx));
    assert_eq!(table.screen.world_env, Some(1));
    assert_eq!(
        (host.world_env)(me, umicraft_modapi_sys::UMI_WORLD_ENV_NONE),
        UmiStatus::OK
    );
    // An empty label gives the slot back.
    assert_eq!(cx.set_screen_button(2, "", ""), UmiStatus::OK);
    table.rebuild(std::iter::once(&*cx));
    assert_eq!(table.screen, crate::ScreenTable::default());
    cx.set_wanted(false);
    assert_eq!(cx.set_screen_button(2, "k", "x"), UmiStatus::DENIED);
}

#[test]
fn a_tag_look_holds_its_mods_frame_and_an_older_struct_has_none() {
    use umicraft_modapi_sys::{UmiTagFrame, UMI_TAG_FRAME_CHROMATIC, UMI_TAG_LOOK_SIZE_1_7};

    let cx = context(true);
    let host = host_table();
    let me = handle_of(&cx);
    let target = UmiLookTarget {
        kind: UMI_LOOK_TARGET_PLAYER,
        entity: 0,
        uuid: [2; 16],
    };
    let pixels = vec![9u8; 64 * 32 * 4];
    let mut frame = UmiTagFrame {
        rgba: pixels.as_ptr(),
        width: 64,
        height: 32,
        left: 8,
        right: 8,
        top: 16,
        scale: 0.5,
        anchor: [2.0, 9.0, 62.0, 23.0],
        outline: 3.0,
        outline_opacity: [1.0, 0.25],
    };
    // A look naming a frame the mod has not given.
    let mut framed = tag("", 0xFF55_FF55);
    framed.frame_image = 1;
    assert_eq!(
        (host.look_tag)(me, &target, UMI_TAG_MAIN, &framed),
        UmiStatus::INVALID_ARGUMENT
    );
    assert_eq!((host.tag_frames)(me, &frame, 1), UmiStatus::OK);
    framed.frame_flags = UMI_TAG_FRAME_CHROMATIC;
    assert_eq!(
        (host.look_tag)(me, &target, UMI_TAG_MAIN, &framed),
        UmiStatus::OK
    );
    let mut table = LookTable::default();
    table.rebuild([&*cx].into_iter());
    let look = table.get(0, Some([2; 16])).unwrap();
    let main = look.tags[0].as_ref().unwrap();
    let held = main.frame_image.as_ref().unwrap();
    assert_eq!((held.width, held.left, held.top), (64, 8, 16));
    assert_eq!((held.outline, held.outline_opacity), (3.0, [1.0, 0.25]));
    assert_eq!(&*held.rgba, &pixels[..]);
    assert!(main.chromatic);

    // New frames leave the looks already set with theirs.
    assert_eq!((host.tag_frames)(me, core::ptr::null(), 0), UmiStatus::OK);
    table.rebuild([&*cx].into_iter());
    let look = table.get(0, Some([2; 16])).unwrap();
    assert!(look.tags[0].as_ref().unwrap().frame_image.is_some());

    // Unknown flag bits, bad frames, too many frames.
    assert_eq!((host.tag_frames)(me, &frame, 1), UmiStatus::OK);
    framed.frame_flags = 2;
    assert_eq!(
        (host.look_tag)(me, &target, UMI_TAG_MAIN, &framed),
        UmiStatus::INVALID_ARGUMENT
    );
    frame.right = 60;
    assert_eq!(
        (host.tag_frames)(me, &frame, 1),
        UmiStatus::INVALID_ARGUMENT
    );
    frame.right = 8;
    let nine = [frame; 9];
    assert_eq!(
        (host.tag_frames)(me, nine.as_ptr(), 9),
        UmiStatus::INVALID_ARGUMENT
    );

    // A 1.7 struct: its tail is not read, even if the memory there says
    // otherwise.
    let mut old = framed;
    old.size = UMI_TAG_LOOK_SIZE_1_7;
    old.frame_image = 7;
    old.frame_flags = 0xFFFF;
    assert_eq!(
        (host.look_tag)(me, &target, UMI_TAG_MAIN, &old),
        UmiStatus::OK
    );
    table.rebuild([&*cx].into_iter());
    let look = table.get(0, Some([2; 16])).unwrap();
    let main = look.tags[0].as_ref().unwrap();
    assert!(main.frame_image.is_none() && !main.chromatic);
    assert_eq!(
        main.frame,
        Some([0x55 as f32 / 255.0, 1.0, 0x55 as f32 / 255.0, 1.0])
    );
    old.size = UMI_TAG_LOOK_SIZE_1_7 - 8;
    assert_eq!(
        (host.look_tag)(me, &target, UMI_TAG_MAIN, &old),
        UmiStatus::INVALID_ARGUMENT
    );

    cx.fail("test");
    assert_eq!((host.tag_frames)(me, &frame, 1), UmiStatus::DENIED);
}

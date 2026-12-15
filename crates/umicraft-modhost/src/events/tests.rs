// SPDX-License-Identifier: MIT OR Apache-2.0

use umicraft_modapi_sys::{UmiEventId, UMI_CHAT_POSITION_SYSTEM, UMI_EVENT_CANCELLED};

use super::*;

#[test]
fn events_are_send() {
    fn assert_send<T: Send>() {}
    assert_send::<PreTick>();
    assert_send::<PostTick>();
    assert_send::<ChatReceived>();
    assert_send::<ChatSend>();
    assert_send::<Connected>();
    assert_send::<Disconnected>();
    assert_send::<ScreenOpened>();
    assert_send::<ScreenClosed>();
    assert_send::<KeyPressed>();
    assert_send::<PacketReceived>();
    assert_send::<PacketSend>();
    assert_send::<Frame>();
    assert_send::<Input>();
    assert_send::<Handshake>();
}

#[test]
fn constructors_fill_header_and_accessors() {
    let tick = PreTick::new(7);
    assert_eq!(tick.tick(), 7);
    assert_eq!(tick.header().id, UmiEventId::PRE_TICK);
    assert_eq!(tick.header().flags, 0);
    assert_eq!(
        tick.header().size as usize,
        size_of::<umicraft_modapi_sys::UmiPreTick>()
    );

    let chat = ChatReceived::new("{\"text\":\"hi\"}", UMI_CHAT_POSITION_SYSTEM);
    assert_eq!(chat.json(), "{\"text\":\"hi\"}");
    assert_eq!(chat.position(), UMI_CHAT_POSITION_SYSTEM);
    assert_eq!(ChatSend::new("/home").text(), "/home");
    assert_eq!(
        Connected::new("example.org:25565").address(),
        "example.org:25565"
    );
    assert_eq!(Disconnected::new("").reason(), "");
    assert_eq!(ScreenOpened::new("chat").name(), "chat");
    assert_eq!(ScreenClosed::new("inventory").name(), "inventory");
}

#[test]
fn payload_points_into_the_owned_string_and_survives_moves() {
    let event = ChatSend::new("hello");
    let ptr_before = event.raw.text.ptr;
    let boxed = Box::new(event);
    assert_eq!(boxed.raw.text.ptr, ptr_before);
    assert_eq!(boxed.raw.text.ptr, boxed.text().as_ptr());
    assert_eq!(boxed.raw.text.len, 5);
}

#[test]
fn clone_repoints_the_payload_at_its_own_buffer() {
    let original = ChatReceived::new("{}", 0);
    let copy = original.clone();
    assert_ne!(copy.raw.json.ptr, original.raw.json.ptr);
    assert_eq!(copy.raw.json.ptr, copy.json().as_ptr());
    assert_eq!(copy.json(), "{}");

    let connected = Connected::new("a");
    let copy = connected.clone();
    assert_ne!(copy.raw.address.ptr, connected.raw.address.ptr);
    assert_eq!(copy.raw.address.ptr, copy.address().as_ptr());
}

#[test]
fn clone_of_a_changed_event_carries_the_current_text_and_no_flags() {
    let mut event = ChatSend::new("old");
    event.set_text("new");
    event.header_mut().flags = UMI_EVENT_CANCELLED;
    let copy = event.clone();
    assert_eq!(copy.text(), "new");
    assert!(!copy.is_cancelled());
}

#[test]
fn setters_replace_text_and_repoint() {
    let mut chat = ChatSend::new("a");
    chat.set_text("longer line");
    assert_eq!(chat.text(), "longer line");
    assert_eq!(chat.raw.text.ptr, chat.text().as_ptr());
    assert_eq!(chat.raw.text.len, 11);

    let mut received = ChatReceived::new("{}", 1);
    received.set_json("[]");
    assert_eq!(received.json(), "[]");
    assert_eq!(received.raw.json.len, 2);
}

#[test]
fn cancel_flag_is_read_back() {
    let mut event = ChatSend::new("x");
    assert!(!event.is_cancelled());
    event.header_mut().flags |= UMI_EVENT_CANCELLED;
    assert!(event.is_cancelled());
}

#[test]
fn header_pointer_is_the_event_address() {
    let mut event = ChatSend::new("x");
    let address = std::ptr::from_mut(&mut event) as usize;
    assert_eq!(event.header_ptr() as usize, address);
}

#[test]
fn table_matches_the_documented_threads_and_flags() {
    assert_eq!(PreTick::THREAD, EventThread::Game);
    assert_eq!(ChatSend::THREAD, EventThread::Game);
    assert_eq!(Connected::THREAD, EventThread::Render);
    assert_eq!(ScreenClosed::THREAD, EventThread::Render);
    const { assert!(ChatSend::CANCELLABLE && ChatSend::MUTABLE) };
    const { assert!(ChatReceived::CANCELLABLE && ChatReceived::MUTABLE) };
    const { assert!(!PreTick::CANCELLABLE && !Connected::MUTABLE) };
}

#[test]
fn known_ids_are_one_to_seventeen() {
    // 13 is `PRE_RENDER` (API 1.1), 14 and 15 the menu events (API 1.2), 16 `INPUT`
    // (API 1.5), 17 `HANDSHAKE` (API 1.6).
    assert!((1..=17).all(|id| is_known(UmiEventId(id))));
    assert!(!is_known(UmiEventId(0)) && !is_known(UmiEventId(18)));
}

#[test]
fn handshake_is_a_mutable_network_event_for_everyone() {
    assert_eq!(Handshake::THREAD, EventThread::Network);
    const { assert!(!Handshake::CANCELLABLE && Handshake::MUTABLE) };
    let event = Handshake::new("mc.example.net", 25566, "proxy.example.net");
    assert_eq!(event.header().id, UmiEventId::HANDSHAKE);
    assert_eq!(
        event.header().size as usize,
        size_of::<umicraft_modapi_sys::UmiHandshake>()
    );
    assert_eq!(
        (event.host(), event.port(), event.address()),
        ("mc.example.net", 25566, "proxy.example.net")
    );
    assert_eq!(event.raw.reserved, [0, 0]);
    assert_eq!(event.target(), None);
}

#[test]
fn handshake_address_only_grows_and_fits_the_server_limit() {
    let mut event = Handshake::new("a.b", 25565, "a.b");
    assert!(event.set_address("a.b\0PAC00013\0"));
    assert!(event.set_address("a.b\0PAC00013\0\0FML\0"));
    // Still checked against the address the event was built with.
    assert!(event.set_address("a.b\0X\0"));
    assert!(!event.set_address("c.d\0PAC00013\0"));
    assert!(!event.set_address("a."));
    assert_eq!(event.address(), "a.b\0X\0");

    let longest = format!("a.b{}", "é".repeat(MAX_HANDSHAKE_ADDRESS_UNITS - 3));
    assert!(event.set_address(&longest));
    assert!(!event.set_address(&format!("{longest}x")));
    assert_eq!(event.raw.address.ptr, event.address().as_ptr());
    assert_eq!(event.raw.address.len, event.address().len());
}

#[test]
fn handshake_clone_repoints_and_keeps_the_original_rule() {
    let mut event = Handshake::new("a.b", 1, "a.b");
    assert!(event.set_address("a.b\0M\0"));
    let mut copy = event.clone();
    assert_eq!(copy.address(), "a.b\0M\0");
    assert_ne!(copy.raw.address.ptr, event.raw.address.ptr);
    assert_ne!(copy.raw.host.ptr, event.raw.host.ptr);
    assert_eq!(copy.raw.host.ptr, copy.host().as_ptr());
    // The rule is the original address, not the one the copy was made from.
    assert!(copy.set_address("a.b"));
    assert!(!copy.set_address("x"));
}

#[test]
fn menu_events_are_targeted_render_events_whose_clone_repoints() {
    let target: crate::manifest::ModId = "suite".to_owned().try_into().unwrap();
    let toggled = ModuleToggled::new(target.clone(), "radar", true);
    let copy = toggled.clone();
    assert_eq!((copy.module(), copy.enabled()), ("radar", true));
    assert_ne!(copy.raw.module.ptr, toggled.raw.module.ptr);
    assert_eq!(copy.target(), Some(&target));
    assert_eq!(ModuleToggled::THREAD, EventThread::Render);

    let pressed = ButtonPressed::new(target.clone(), "", "reset");
    let copy = pressed.clone();
    assert_eq!((copy.module(), copy.key()), ("", "reset"));
    assert_eq!(copy.raw.key.len, 5);
    assert_eq!(copy.target(), Some(&target));
    assert_eq!(ButtonPressed::THREAD, EventThread::Render);
}

#[test]
fn packet_events_carry_id_and_body_and_clone_repoints() {
    let original = PacketReceived::new(0x0A, &[1, 2, 3]);
    assert_eq!(original.id(), 0x0A);
    assert_eq!(original.data(), [1, 2, 3]);
    assert_eq!(original.header().id, UmiEventId::PACKET_RECEIVED);
    assert_eq!(
        original.header().size as usize,
        size_of::<umicraft_modapi_sys::UmiPacket>()
    );
    assert_eq!(original.raw.data.ptr, original.data().as_ptr());
    assert_eq!(original.raw.data.len, 3);

    let copy = original.clone();
    assert_ne!(copy.raw.data.ptr, original.raw.data.ptr);
    assert_eq!(copy.raw.data.ptr, copy.data().as_ptr());
    assert_eq!(copy.data(), [1, 2, 3]);

    let send = PacketSend::new(0x01, &[]);
    assert_eq!(send.header().id, UmiEventId::PACKET_SEND);
    assert!(send.raw.data.ptr.is_null() && send.raw.data.len == 0);
    assert!(send.data().is_empty());
}

#[test]
fn packet_events_are_cancellable_immutable_network_events() {
    assert_eq!(PacketReceived::THREAD, EventThread::Network);
    assert_eq!(PacketSend::THREAD, EventThread::Network);
    const { assert!(PacketReceived::CANCELLABLE && PacketSend::CANCELLABLE) };
    const { assert!(!PacketReceived::MUTABLE && !PacketSend::MUTABLE) };
    assert_eq!(PacketSend::new(1, &[]).target(), None);
}

#[test]
fn key_pressed_is_aimed_at_one_mod_and_the_others_at_everyone() {
    let id: ModId = "target".to_owned().try_into().unwrap();
    let event = KeyPressed::new(id.clone(), "jump");
    assert_eq!(event.target(), Some(&id));
    assert_eq!(event.clone().target(), Some(&id));
    assert_eq!(event.key(), "jump");
    assert_eq!(event.header().id, UmiEventId::KEY_PRESSED);
    assert_eq!(KeyPressed::THREAD, EventThread::Render);
    assert_eq!(PreTick::new(1).target(), None);
    assert_eq!(ChatSend::new("x").target(), None);
}

fn facts() -> FrameFacts {
    FrameFacts {
        now_ms: 123_456,
        position: [1.5, 64.0, -3.25],
        fps: 144,
        frame_ms: 6.9,
        yaw: -90.0,
        pitch: 12.5,
        left_clicks: 2,
        right_clicks: 1,
        ping_ms: Some(42),
        sprinting: true,
        camera: FrameCamera {
            eye: [1.5, 65.62, -3.25],
            render_origin: [1.0, 65.0, -4.0],
            viewport: [1920, 1080],
            gui_scale: 3.0,
            fov_y: 77.0,
            aspect: 1920.0 / 1080.0,
            ..FrameCamera::default()
        },
    }
}

#[test]
fn frame_fills_header_payload_and_accessors() {
    let frame = Frame::new(facts());
    assert_eq!(frame.header().id, UmiEventId::FRAME);
    assert_eq!(frame.header().flags, 0);
    assert_eq!(
        frame.header().size as usize,
        size_of::<umicraft_modapi_sys::UmiFrame>()
    );
    assert_eq!(frame.facts(), facts());
    assert_eq!(frame.now_ms(), 123_456);
    assert_eq!(frame.position(), [1.5, 64.0, -3.25]);
    assert_eq!((frame.fps(), frame.frame_ms()), (144, 6.9));
    assert_eq!((frame.yaw(), frame.pitch()), (-90.0, 12.5));
    assert_eq!((frame.left_clicks(), frame.right_clicks()), (2, 1));
    assert_eq!(frame.ping_ms(), Some(42));
    assert!(frame.sprinting());
    assert_eq!(frame.raw.sprinting, 1);
}

#[test]
fn frame_ping_unknown_is_minus_one_in_the_payload() {
    let unknown = Frame::new(FrameFacts {
        ping_ms: None,
        sprinting: false,
        ..facts()
    });
    assert_eq!(unknown.raw.ping_ms, -1);
    assert_eq!(unknown.raw.sprinting, 0);
    assert_eq!(unknown.ping_ms(), None);
    assert!(!unknown.sprinting());

    let huge = Frame::new(FrameFacts {
        ping_ms: Some(u32::MAX),
        ..facts()
    });
    assert_eq!(
        huge.raw.ping_ms, -1,
        "a ping the ABI cannot hold is unknown"
    );
    let zero = Frame::new(FrameFacts {
        ping_ms: Some(0),
        ..facts()
    });
    assert_eq!(zero.ping_ms(), Some(0));
}

#[test]
fn frame_is_a_render_event_that_mods_cannot_cancel_or_change() {
    assert_eq!(Frame::THREAD, EventThread::Render);
    const { assert!(!Frame::CANCELLABLE && !Frame::MUTABLE) };
    assert_eq!(Frame::ID, UmiEventId::FRAME);
}

fn input_facts(pointed: PointedFacts) -> InputFacts {
    InputFacts {
        now_ms: 1234,
        attack_held: true,
        use_held: false,
        attack_presses: 2,
        use_presses: 0,
        game_focus: true,
        hand: HandFacts {
            tick: 99,
            swing_progress: 0.5,
            using_item: false,
            held: Some(crate::world::HeldItem { id: 276, damage: 0 }),
            held_use: UseKind::Block,
            held_is_block: false,
            pointed,
        },
    }
}

#[test]
fn input_round_trips_every_pointed_kind() {
    for pointed in [
        PointedFacts::Miss,
        PointedFacts::Block {
            position: [1, 64, -3],
            face: 1,
            state: 2 << 4,
            point: [1.5, 65.0, -2.5],
            distance: 2.25,
        },
        PointedFacts::Entity {
            id: 42,
            point: [0.0, 65.0, 3.0],
            distance: 3.0,
        },
    ] {
        let facts = input_facts(pointed);
        assert_eq!(Input::new(facts).facts(), facts);
    }
}

#[test]
fn input_payload_uses_the_wire_values() {
    use umicraft_modapi_sys::{UMI_POINTED_ENTITY, UMI_POINTED_MISS, UMI_USE_ACTION_BLOCK};
    let miss = Input::new(input_facts(PointedFacts::Miss));
    assert_eq!(miss.raw.pointed_kind, UMI_POINTED_MISS);
    assert_eq!(miss.raw.pointed_entity, -1);
    assert_eq!(miss.raw.held_use_action, UMI_USE_ACTION_BLOCK);
    assert_eq!(miss.header().id, UmiEventId::INPUT);
    assert_eq!(
        miss.header().size as usize,
        size_of::<umicraft_modapi_sys::UmiInput>()
    );
    let empty_hand = Input::new(InputFacts::default());
    assert_eq!(empty_hand.raw.held_item, -1);
    let hit = Input::new(input_facts(PointedFacts::Entity {
        id: 7,
        point: [0.0; 3],
        distance: 1.0,
    }));
    assert_eq!(
        (hit.raw.pointed_kind, hit.raw.pointed_entity),
        (UMI_POINTED_ENTITY, 7)
    );
}

#[test]
fn input_is_a_render_event_that_mods_cannot_cancel_or_change() {
    assert_eq!(Input::THREAD, EventThread::Render);
    const { assert!(!Input::CANCELLABLE && !Input::MUTABLE) };
}

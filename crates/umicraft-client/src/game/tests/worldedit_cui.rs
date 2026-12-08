// SPDX-License-Identifier: MIT OR Apache-2.0

//! The WorldEdit CUI mod against the fake server (ADR-0107): a client with the
//! mod off sends nothing on `WECUI`, one with it on greets the server once.

use std::time::{Duration, Instant};

use umicraft_testkit::fake_server::{start, FakeServerConfig};

use crate::game::{CuiPaint, GameEvent, Session};
use crate::network::NetworkConfig;

/// Joins the fake server, with `paint` sent as the window sends it at connect,
/// and returns the plugin messages the server got.
fn plugin_messages(paint: Option<CuiPaint>) -> Vec<(String, Vec<u8>)> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("a runtime");
    let server = runtime
        .block_on(start(FakeServerConfig::default()))
        .expect("the fake server binds");
    let observed = server.observed();
    let session = Session::start(
        NetworkConfig {
            host: "127.0.0.1".to_string(),
            port: server.addr.port(),
            name: "cui".to_string(),
            session: None,
            view_distance: 2,
            chat_mode: 0,
            chat_colors: true,
            skin_parts: 0,
            brand: "vanilla".to_string(),
            locale: "en_US".to_string(),
            handshake_host: None,
            decline_server_packs: true,
            account_skin: false,
        },
        crate::game::SessionMods::default(),
    )
    .expect("the session starts");
    session
        .events()
        .send(GameEvent::WorldEditCui(paint))
        .expect("the game thread listens");
    // The teleport answer and a few keepalives after it: the join is over.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        while session.frames().try_recv().is_ok() {}
        let seen = observed.snapshot();
        if !seen.placements.is_empty() && seen.keepalive_echoes.len() >= 3 {
            return seen.plugin_messages;
        }
        assert!(
            Instant::now() < deadline,
            "the client never joined: {seen:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn with_the_mod_off_nothing_is_registered_or_sent() {
    assert_eq!(plugin_messages(None), []);
}

#[test]
fn with_the_mod_on_the_server_is_greeted_once() {
    let paint = CuiPaint {
        colors: [0; 5],
        grid: None,
    };
    assert_eq!(
        plugin_messages(Some(paint)),
        [
            ("REGISTER".to_string(), b"WECUI".to_vec()),
            ("WECUI".to_string(), b"v|3".to_vec()),
        ]
    );
}

// SPDX-License-Identifier: MIT OR Apache-2.0

//! The network thread body: runtime, connect, login, play.

use std::sync::Arc;
use std::thread::JoinHandle;

use tokio::sync::mpsc::Receiver as CommandReceiver;
use umicraft_auth::HttpSessionServer;
use umicraft_net::login::{login_offline, login_online};
use umicraft_net::play::{drive, PlayOptions, PlaySession, SessionCounters, SessionEnd};
use umicraft_net::Connection;
use umicraft_protocol::PlayServerbound;
use umicraft_ui::menus::ConnectStage;

use super::mod_filter::{ModPacketFilter, NetMods};
use super::NetworkConfig;
use crate::error::ClientError;
use crate::game::GameEvent;
use crate::screens::connection_end::{ConnectionEnd, EndPhase};

/// Starts the network thread and returns its join handle.
///
/// The thread exits when the connection fails, the server disconnects, or the
/// command channel is closed (which happens when the game thread stops). A
/// failure or a kick reaches the game thread as [`GameEvent::Disconnected`].
/// `mods` carries the packet hooks of the external mods; they move into the
/// thread, which alone dispatches on them.
///
/// # Errors
/// [`ClientError::Network`] when the OS refuses to start the thread.
pub fn spawn(
    config: NetworkConfig,
    events: crossbeam_channel::Sender<GameEvent>,
    commands: CommandReceiver<PlayServerbound>,
    counters: Arc<SessionCounters>,
    mods: NetMods,
) -> Result<JoinHandle<()>, ClientError> {
    let handle = std::thread::Builder::new()
        .name("umicraft-net".to_string())
        .spawn(move || {
            // Packets, Keep Alive included, are read as soon as they arrive.
            crate::thread_priority::set_current(crate::thread_priority::Priority::AboveNormal);
            run_thread(config, events, commands, &counters, mods);
        })
        .map_err(|error| ClientError::Network(format!("spawn network thread: {error}")))?;
    Ok(handle)
}

fn run_thread(
    config: NetworkConfig,
    events: crossbeam_channel::Sender<GameEvent>,
    commands: CommandReceiver<PlayServerbound>,
    counters: &SessionCounters,
    mods: NetMods,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = events.send(GameEvent::Disconnected(ConnectionEnd::other(
                EndPhase::Connecting,
                format!("could not start network runtime: {error}"),
            )));
            return;
        }
    };
    let ended = runtime.block_on(run_session(&config, &events, commands, counters, mods));
    if let Some(reason) = ended {
        let _ = events.send(GameEvent::Disconnected(reason));
    }
}

/// Connects, logs in and drives the play state.
///
/// Returns the message for the game thread, or `None` when the game thread
/// itself ended the session by dropping the command sender.
async fn run_session(
    config: &NetworkConfig,
    events: &crossbeam_channel::Sender<GameEvent>,
    mut commands: CommandReceiver<PlayServerbound>,
    counters: &SessionCounters,
    mut mods: NetMods,
) -> Option<ConnectionEnd> {
    let mut connection = match Connection::connect(&config.host, config.port).await {
        Ok(connection) => connection,
        Err(error) => return Some(ConnectionEnd::from_error(EndPhase::Connecting, &error)),
    };
    // `GuiConnecting` switches from `connect.connecting` to
    // `connect.authorizing` as soon as the socket is open.
    let _ = events.send(GameEvent::ConnectStage(ConnectStage::LoggingIn));
    // The mods may append to the address the server reads (API 1.6, ADR-0109).
    let address = mods.handshake_address(
        &config.host,
        config.port,
        config.handshake_host.as_deref().unwrap_or(&config.host),
    );
    let logged_in = match &config.session {
        Some(session) => {
            login_online(
                &mut connection,
                session,
                &HttpSessionServer::new(),
                Some(&address),
            )
            .await
        }
        None => login_offline(&mut connection, &config.name, Some(&address)).await,
    };
    let profile = match logged_in {
        Ok(profile) => profile,
        Err(error) => return Some(ConnectionEnd::from_error(EndPhase::Connecting, &error)),
    };
    tracing::info!(
        host = %config.host,
        port = config.port,
        username = %profile.username,
        "logged in"
    );

    let mut session = PlaySession::new(PlayOptions {
        view_distance: config.view_distance,
        chat_mode: config.chat_mode,
        chat_colors: config.chat_colors,
        skin_parts: config.skin_parts,
        brand: config.brand.clone(),
        locale: config.locale.clone(),
        decline_server_packs: config.decline_server_packs,
    });
    // A full inbox blocks this thread in `send`, which slows the server down
    // through TCP instead of losing world data. A closed inbox means the game
    // thread is gone; the command channel closes with it and ends the loop.
    let forward = |event| {
        let _ = events.send(GameEvent::Net(event));
    };
    let mut filter = ModPacketFilter::new(mods);
    match drive(
        &mut connection,
        &mut session,
        &mut commands,
        counters,
        &mut filter,
        forward,
    )
    .await
    {
        Ok(SessionEnd::CommandsClosed) => None,
        Ok(SessionEnd::Kicked(reason)) => Some(ConnectionEnd::kicked(reason)),
        Err(error) => Some(ConnectionEnd::from_error(EndPhase::Playing, &error)),
    }
}

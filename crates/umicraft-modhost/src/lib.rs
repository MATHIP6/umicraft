// SPDX-License-Identifier: MIT OR Apache-2.0

//! Host side of the Umicraft modding API (ADR-0086).
//!
//! F3.1 covers the part that needs no native code: reading a mod's `mod.toml`
//! ([`Manifest`]) and deciding which of the installed mods load, and in which order
//! ([`resolve`]). Every mod that cannot load comes back with a [`RejectReason`] whose
//! `Display` is written for the player, so the launcher can show why instead of
//! failing silently.
//!
//! F3.2 adds the native side: [`discover`] finds installed mods, [`TrustList`] gates
//! libraries by SHA-256, [`CrashSentinel`] detects an unclean exit, and [`ModHost`]
//! loads libraries and runs their lifecycle. All `unsafe` is confined to `ffi`.
//!
//! F3.3 adds dispatch: the [`events`] the host emits, [`ModHost::install`] which
//! adapts each mod's handlers onto a core `EventBus` (intercept handlers run on the
//! owning thread under a time budget, observers on a per-mod worker thread), and
//! per-mod [`ModStats`].
//!
//! F3.4 adds what the player sees ([`ui`]): schema settings, HUD widgets, key bindings and
//! client commands that mods declare during init, plus the [`ModHost`] methods the mods
//! menu, the HUD, the controls page and the chat use.
//!
//! F3.6 adds the `player_physics` service ([`PhysicsChain`], built by
//! [`ModHost::physics`]) and read-only world queries ([`WorldQuery`], lent to the game
//! thread with [`with_world`]), plus the render-thread entity snapshot
//! ([`EntitySnapshot`], lent with [`with_entity_snapshot`]).
//!
//! F3.8 adds what the client needs to show mods honestly: [`ModHost::profile`]
//! (counters and [`ModState`], with the first failure's reason), the manager data of
//! [`ModView`] and [`LoadFailure::manifest`], [`TrustList::trust`], and a per-instance
//! [`CrashSentinel`] built on a file lock.

mod budget;
mod camera;
mod context;
mod discover;
mod dispatch;
pub mod error;
pub mod events;
mod ffi;
pub mod glyphs;
mod hook;
mod host;
mod input;
mod load;
pub mod looks;
pub mod manifest;
mod packets;
mod physics;
mod post;
mod post_pass;
mod profile;
pub mod resolve;
pub mod screen;
mod sentinel;
mod service;
mod snapshot;
pub mod tag_frames;
mod trust;
pub mod ui;
mod worker;
mod world;
mod world_layer;

pub use budget::{ModStats, BUDGET, HUD_BUDGET, LOG_EVERY, MAX_CONSECUTIVE_OVERRUNS};
pub use camera::CameraChain;
pub use context::{ModContext, Subscription};
pub use discover::{discover, Discovered};
pub use dispatch::install_mod;
pub use error::{
    ConfigError, ConfigureError, DeclareError, DiscoverError, EnableError, IdError, LoadError,
    LoadFailure, ManifestError, TrustError,
};
pub use events::{
    ButtonPressed, ChatReceived, ChatSend, Connected, Disconnected, EventThread, Frame,
    FrameCamera, FrameFacts, HandFacts, Handshake, HostEvent, Input, InputFacts, KeyPressed,
    ModuleToggled, PacketReceived, PacketSend, PointedFacts, PostTick, PreRender, PreTick,
    ScreenClosed, ScreenOpened, UseKind, MAX_HANDSHAKE_ADDRESS_UNITS,
};
pub use ffi::{host_table, UserPtr};
pub use glyphs::{
    is_marker, merge_glyph_sets, GlyphImage, GlyphSet, GlyphSetParts, MAX_GLYPH_OFFSET,
    MAX_GLYPH_SETS, MAX_GLYPH_SIZE,
};
pub use host::ModHost;
pub use input::{InputAction, InputQueue, InputRequest, INPUT_QUEUE_CAPACITY, MAX_LOOK_DELTA};
pub use looks::{
    BodyLook, EntityLook, ItemLook, LookPart, LookTable, LookTarget, LooksStamp, ModelLook,
    TagLook, TagState, TagTeams, MAX_ITEM_NBT_BYTES, MAX_LOOK_TARGETS, MAX_TAG_TEXT_UNITS,
};
pub use manifest::{
    library_file_name, platform_dir, ApiVersion, ApiVersionError, Arch, Load, Manifest, ModId, Os,
    Permissions, ServiceId, KNOWN_SERVICES, PLAYER_PHYSICS,
};
pub use packets::{PacketOutbox, MAX_PACKET_BODY_BYTES};
pub use physics::PhysicsChain;
pub use post::{compose, validate, PostShaderError, MAX_SOURCE_BYTES, PRELUDE};
pub use post_pass::{PostPassView, MAX_POST_PASSES};
pub use profile::{ModProfile, ModState};
pub use resolve::{resolve, Candidate, RejectReason, Rejection, Resolution};
pub use screen::{
    screen_button_pressed, ScreenButton, ScreenSlot, ScreenTable, MAX_SCREEN_KEY_BYTES,
    MAX_SCREEN_LABEL_UNITS, SCREEN_SLOTS,
};
pub use sentinel::{Arming, CrashSentinel, SentinelGuard};
pub use snapshot::{with_entity_snapshot, EntitySnapshot, MAX_SNAPSHOT_ENTITIES};
pub use tag_frames::{
    TagFrame, TagFrameParts, MAX_TAG_FRAME_ANCHOR, MAX_TAG_FRAME_OUTLINE, MAX_TAG_FRAME_SCALE,
};
pub use trust::{sha256_file, TrustList};
pub use ui::commands::{CommandOutcome, CommandTable};
pub use ui::config::ExternalModConfig;
pub use ui::hud::DrawnWidget;
pub use ui::menu::ModuleDef;
pub use ui::settings::{SettingSpec, SettingSpecKind};
pub use ui::shared::HostShared;
pub use ui::view::{KeyBinding, ModView, ModuleView, SettingView, WidgetView};
pub use worker::QUEUE_CAPACITY;
pub use world::{
    with_world, Effect, EntityEffects, EntityTexts, EntityView, HeldItem, WorldQuery,
    MAX_ENTITY_EFFECTS,
};
pub use world_layer::{
    Highlight, WorldDraw, WorldLine, WorldTriangle, MAX_HIGHLIGHTS, MAX_WORLD_LAYERS,
    MAX_WORLD_LINES, MAX_WORLD_TRIANGLES,
};

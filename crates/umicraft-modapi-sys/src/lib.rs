// SPDX-License-Identifier: MIT OR Apache-2.0

//! The C ABI of the Umicraft modding API (ADR-0087).
//!
//! Everything here is `#[repr(C)]` or `#[repr(transparent)]`, so C, C++, Zig
//! and Rust mods see the same layout. The crate is the single source of truth
//! for `include/umicraft.h` (generated with cbindgen, see `tools/gen-header.sh`).
//!
//! The crate contains no `unsafe`: it only declares types. Reading through the
//! raw pointers is the job of the `ffi` modules of `umicraft-modapi` and
//! `umicraft-modhost`. Structs holding raw pointers or `extern "C"` callbacks
//! are deliberately not `Send`/`Sync`; wrappers that move them across threads
//! must justify that themselves.

mod camera;
mod events;
mod exports;
mod glyph;
mod host;
mod input;
mod look;
mod screen;
mod services;
mod types;
mod ui;
mod world;

pub use camera::{UmiCameraCx, UmiCameraFn, UmiCameraInput, UmiRenderCamera};
pub use events::{
    UmiButtonPressed, UmiChatReceived, UmiChatSend, UmiConnected, UmiDisconnected, UmiEventHeader,
    UmiEventId, UmiFrame, UmiHandshake, UmiKeyPressed, UmiModuleToggled, UmiPacket, UmiPostTick,
    UmiPreRender, UmiPreTick, UmiScreen, UMI_CHAT_POSITION_ACTION_BAR, UMI_CHAT_POSITION_CHAT,
    UMI_CHAT_POSITION_SYSTEM, UMI_EVENT_CANCELLABLE, UMI_EVENT_CANCELLED, UMI_EVENT_MUTABLE,
};
pub use exports::{
    UmiModApiVersionFn, UmiModInitFn, UmiModShutdownFn, UMI_MOD_API_VERSION_SYMBOL,
    UMI_MOD_INIT_SYMBOL, UMI_MOD_SHUTDOWN_SYMBOL,
};
pub use glyph::{
    UmiGlyph, UmiGlyphImage, UmiGlyphSet, UMI_GLYPH_MAX_GLYPHS, UMI_GLYPH_MAX_IMAGES,
    UMI_GLYPH_MAX_IMAGE_SIDE, UMI_GLYPH_MAX_PIXEL_BYTES, UMI_GLYPH_MAX_SEQUENCE_BYTES,
};
pub use host::{UmiHandlerFn, UmiHost, UmiLevel, UmiMode};
pub use input::{
    UmiInput, UMI_INPUT_ACTION_ATTACK, UMI_INPUT_ACTION_USE, UMI_MAX_INPUT_PRESSES,
    UMI_POINTED_BLOCK, UMI_POINTED_ENTITY, UMI_POINTED_MISS, UMI_USE_ACTION_BLOCK,
    UMI_USE_ACTION_BOW, UMI_USE_ACTION_DRINK, UMI_USE_ACTION_EAT, UMI_USE_ACTION_NONE,
};
pub use look::{
    UmiBodyLook, UmiItemLook, UmiLookTarget, UmiTagFrame, UmiTagLook, UmiTagState, UMI_LOOK_MODEL,
    UMI_LOOK_MODEL_PLAYER, UMI_LOOK_OPACITY, UMI_LOOK_SCALE, UMI_LOOK_SLOT_CHEST,
    UMI_LOOK_SLOT_FEET, UMI_LOOK_SLOT_HEAD, UMI_LOOK_SLOT_HELD, UMI_LOOK_SLOT_LEGS,
    UMI_LOOK_TARGET_ENTITY, UMI_LOOK_TARGET_PLAYER, UMI_TAG_ABOVE, UMI_TAG_BELOW,
    UMI_TAG_FRAMES_MAX, UMI_TAG_FRAME_CHROMATIC, UMI_TAG_FRAME_MAX_SIDE, UMI_TAG_LOOK_SIZE_1_7,
    UMI_TAG_MAIN, UMI_TAG_TEAMS_ALWAYS, UMI_TAG_TEAMS_HIDE_OTHER, UMI_TAG_TEAMS_HIDE_OWN,
    UMI_TAG_TEAMS_NEVER,
};
pub use screen::{
    UMI_SCREEN_BUTTON_MODULE, UMI_SCREEN_INVENTORY_BUTTON, UMI_SCREEN_INVENTORY_COSMETICS,
    UMI_SCREEN_MENU_ACHIEVEMENTS, UMI_SCREEN_MENU_STATS, UMI_SCREEN_SLOTS, UMI_WORLD_ENV_NONE,
};
pub use services::{
    UmiEffect, UmiEntity, UmiEntityVisitFn, UmiPhysicsCx, UmiPhysicsFn, UmiPhysicsInput,
    UmiPlayerPhysics, UmiServiceMode, UMI_EFFECT_HIDE_PARTICLES, UMI_ENTITY_INVISIBLE,
    UMI_ENTITY_IN_TAB_LIST, UMI_ENTITY_LIVING, UMI_ENTITY_ON_FIRE, UMI_ENTITY_SNEAKING,
    UMI_ENTITY_SPECTATOR, UMI_ENTITY_SPRINTING, UMI_ENTITY_TEAMMATE, UMI_ENTITY_USING_ITEM,
    UMI_ENTITY_VISIBLE, UMI_GAME_MODE_ADVENTURE, UMI_GAME_MODE_CREATIVE, UMI_GAME_MODE_SPECTATOR,
    UMI_GAME_MODE_SURVIVAL, UMI_INPUT_JUMP, UMI_INPUT_SNEAK, UMI_INPUT_SPRINT,
    UMI_MAX_ENTITY_EFFECTS, UMI_NO_COLOR, UMI_PHYSICS_ALLOW_FLYING, UMI_PHYSICS_FLYING,
    UMI_PHYSICS_IN_WATER, UMI_PHYSICS_ON_GROUND, UMI_PHYSICS_SNEAKING, UMI_PHYSICS_SPRINTING,
};
pub use types::{
    UmiBytes, UmiModContext, UmiModHandle, UmiStatus, UmiStr, UmiVersion, UMI_API_VERSION,
};
pub use ui::{
    UmiCommandFn, UmiHudCx, UmiHudDrawFn, UmiHudPlacement, UmiModuleDef, UmiSettingDef,
    UmiSettingKind, UmiSettingValue, UMI_ATTACH_HUD_WIDGET, UMI_ATTACH_POST_PASS,
    UMI_ATTACH_WORLD_LAYER, UMI_HUD_ANCHOR_SCREEN, UMI_MODULE_DEFAULT_ON,
};
pub use world::{UmiWorldCx, UmiWorldDrawFn, UMI_WORLD_FILL, UMI_WORLD_THROUGH_WALLS};

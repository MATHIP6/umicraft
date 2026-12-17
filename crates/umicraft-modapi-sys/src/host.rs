// SPDX-License-Identifier: MIT OR Apache-2.0

//! The function table the host hands to a mod.

use core::ffi::c_void;

use crate::{
    UmiBodyLook, UmiBytes, UmiCameraCx, UmiCameraFn, UmiCommandFn, UmiEntity, UmiEntityVisitFn,
    UmiEventHeader, UmiEventId, UmiGlyphSet, UmiHudCx, UmiHudDrawFn, UmiHudPlacement, UmiItemLook,
    UmiLookTarget, UmiModHandle, UmiModuleDef, UmiPhysicsCx, UmiPhysicsFn, UmiServiceMode,
    UmiSettingDef, UmiSettingValue, UmiStatus, UmiStr, UmiTagFrame, UmiTagLook, UmiVersion,
    UmiWorldCx, UmiWorldDrawFn,
};

/// How a handler takes part in an event.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UmiMode(pub u32);

impl UmiMode {
    /// The handler only watches the event.
    pub const OBSERVE: Self = Self(0);
    /// The handler may change or cancel the event.
    pub const INTERCEPT: Self = Self(1);
}

/// Severity of a log message.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UmiLevel(pub u32);

impl UmiLevel {
    /// Something failed.
    pub const ERROR: Self = Self(1);
    /// Something is suspicious.
    pub const WARN: Self = Self(2);
    /// Normal progress information.
    pub const INFO: Self = Self(3);
    /// Developer diagnostics.
    pub const DEBUG: Self = Self(4);
    /// Very verbose diagnostics.
    pub const TRACE: Self = Self(5);
}

/// Event callback: receives the payload and the `user` pointer given to
/// `subscribe`, which the host passes back untouched.
pub type UmiHandlerFn = extern "C" fn(event: *mut UmiEventHeader, user: *mut c_void) -> UmiStatus;

/// The host function table, append-only (ADR-0087).
///
/// A mod must check `size` before using a field added in a later minor.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct UmiHost {
    /// Size in bytes of this struct as the host built it.
    pub size: usize,
    /// API version the host implements.
    pub version: UmiVersion,
    /// Logs `msg` on behalf of mod `me` at `level`.
    pub log: extern "C" fn(me: UmiModHandle, level: UmiLevel, msg: UmiStr),
    /// Registers `handler` for `event`; lower `priority` runs first. Returns
    /// `INVALID_ARGUMENT` for an unknown event or mode, or a null handler.
    ///
    /// `handler` is an `Option` because a C mod may pass `NULL`: a bare
    /// function pointer must never be null in Rust, and `Option` of it has
    /// the same ABI with null as `None`.
    pub subscribe: extern "C" fn(
        me: UmiModHandle,
        event: UmiEventId,
        mode: UmiMode,
        priority: i32,
        handler: Option<UmiHandlerFn>,
        user: *mut c_void,
    ) -> UmiStatus,
    /// Replaces the text of the event being intercepted (`CHAT_RECEIVED`:
    /// the JSON; `CHAT_SEND`: the line). Later handlers and the client see the
    /// new text. Returns `DENIED` unless the event carries
    /// `UMI_EVENT_MUTABLE`, `INVALID_ARGUMENT` for another event or invalid
    /// UTF-8. Added in API 0.2.
    pub event_set_text: extern "C" fn(event: *mut UmiEventHeader, text: UmiStr) -> UmiStatus,
    /// Declares a setting (during `umi_mod_init` only). `CONFLICT` for a
    /// key already used, `INVALID_ARGUMENT` for an invalid definition.
    /// Added in API 0.3.
    pub register_setting: extern "C" fn(me: UmiModHandle, def: *const UmiSettingDef) -> UmiStatus,
    /// Reads the current value of setting `key` into `out`; callable from any
    /// thread at any time. `INVALID_ARGUMENT` for an unknown key.
    pub setting_get:
        extern "C" fn(me: UmiModHandle, key: UmiStr, out: *mut UmiSettingValue) -> UmiStatus,
    /// Declares a HUD widget `key` (during `umi_mod_init` only), drawn by
    /// `draw` each frame while the mod is enabled. The player can move and
    /// scale it in the mods menu; `placement` is the default.
    pub register_hud_widget: extern "C" fn(
        me: UmiModHandle,
        key: UmiStr,
        label: UmiStr,
        placement: UmiHudPlacement,
        draw: Option<UmiHudDrawFn>,
        user: *mut c_void,
    ) -> UmiStatus,
    /// Adds a text line to the widget being drawn (`color`: `0xRRGGBB`).
    pub hud_line: extern "C" fn(hud: *mut UmiHudCx, text: UmiStr, color: u32) -> UmiStatus,
    /// Adds free text at `(x, y)` inside the widget, in widget pixels.
    pub hud_label: extern "C" fn(
        hud: *mut UmiHudCx,
        x: f32,
        y: f32,
        text: UmiStr,
        color: u32,
        alpha: f32,
        scale: f32,
    ) -> UmiStatus,
    /// Adds a boxed cell (a key of a keystrokes display, for instance).
    pub hud_cell: extern "C" fn(
        hud: *mut UmiHudCx,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        pressed: u8,
        text: UmiStr,
        color: u32,
    ) -> UmiStatus,
    /// Adds a filled rectangle.
    pub hud_tick: extern "C" fn(
        hud: *mut UmiHudCx,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: u32,
        alpha: f32,
    ) -> UmiStatus,
    /// Reserves at least `width` x `height` widget pixels for labels, cells
    /// and ticks, which do not size the widget by themselves.
    pub hud_reserve: extern "C" fn(hud: *mut UmiHudCx, width: f32, height: f32) -> UmiStatus,
    /// Declares a key binding `key` (during `umi_mod_init` only), listed on
    /// the controls page under the mod's name. `default_binding` is a key
    /// name such as `KeyG` or `Mouse4`, or empty for unbound. A press fires
    /// `KEY_PRESSED` for this mod only.
    pub register_key: extern "C" fn(
        me: UmiModHandle,
        key: UmiStr,
        label: UmiStr,
        default_binding: UmiStr,
    ) -> UmiStatus,
    /// Declares the client command `/<name>` (during `umi_mod_init` only);
    /// the line is not sent to the server. `CONFLICT` if another mod took
    /// the name.
    pub register_command: extern "C" fn(
        me: UmiModHandle,
        name: UmiStr,
        usage: UmiStr,
        run: Option<UmiCommandFn>,
        user: *mut c_void,
    ) -> UmiStatus,
    /// Shows `text` as a local chat line (never sent); callable from any
    /// thread.
    pub chat_print: extern "C" fn(me: UmiModHandle, text: UmiStr) -> UmiStatus,
    /// Queues the serverbound play packet `id` with body `data` (no length
    /// prefix) for the network thread; callable from any thread after init.
    /// `DENIED` without the `network_packets` permission or while the mod is
    /// disabled, `INVALID_ARGUMENT` for a body the client would not send
    /// itself, `BUSY` when the queue is full. Added in API 0.4.
    pub packet_send: extern "C" fn(me: UmiModHandle, id: u32, data: UmiBytes) -> UmiStatus,
    /// Wraps or replaces the `player_physics` service (during `umi_mod_init`
    /// only). `DENIED` without the `movement` permission or when `mod.toml` does
    /// not declare the service in `wraps` (or `replaces`), `CONFLICT` for a
    /// second layer of the same mod. Added in API 0.5.
    pub register_physics: extern "C" fn(
        me: UmiModHandle,
        mode: UmiServiceMode,
        step: Option<UmiPhysicsFn>,
        user: *mut c_void,
    ) -> UmiStatus,
    /// Runs the inner layers (and the built-in step) on the state the running
    /// wrapper was given, once. `UNSUPPORTED` for a replacing layer, `DENIED`
    /// for a second call. Added in API 0.5.
    pub physics_next: extern "C" fn(cx: *mut UmiPhysicsCx) -> UmiStatus,
    /// Reads the block at `(x, y, z)` into `out` as `id << 4 | metadata`.
    /// Only on the game thread, inside a callback (a game-event intercept
    /// handler, a command or a physics layer), else `UNSUPPORTED`;
    /// `UNAVAILABLE` for a chunk that is not loaded. Added in API 0.5.
    pub world_block:
        extern "C" fn(me: UmiModHandle, x: i32, y: i32, z: i32, out: *mut u32) -> UmiStatus,
    /// Calls `visit` for every entity of the world but the local player; same
    /// thread rule as `world_block`. Added in API 0.5.
    pub world_entities: extern "C" fn(
        me: UmiModHandle,
        visit: Option<UmiEntityVisitFn>,
        user: *mut c_void,
    ) -> UmiStatus,
    /// Adds a post-process pass over the world picture (during `umi_mod_init`
    /// only): `wgsl` is a fragment shader `fs_main` written against the
    /// prelude of `docs/modding/post.md`, validated with naga before it is
    /// accepted (`INVALID_ARGUMENT`, the reason in the log). `CONFLICT` for a
    /// key the mod already used. Added in API 0.6.
    pub register_post_pass:
        extern "C" fn(me: UmiModHandle, key: UmiStr, label: UmiStr, wgsl: UmiStr) -> UmiStatus,
    /// Sets `umi.params[index]` (0..=3) of the mod's pass `key`, from any
    /// thread; the next frame uses it. Added in API 0.6.
    pub post_set_param: extern "C" fn(
        me: UmiModHandle,
        key: UmiStr,
        index: u32,
        x: f32,
        y: f32,
        z: f32,
        w: f32,
    ) -> UmiStatus,
    /// Wraps or replaces the `render_camera` service (during `umi_mod_init`
    /// only). `DENIED` without the `camera` permission or when `mod.toml` does
    /// not declare the service in `wraps` (or `replaces`), `CONFLICT` for a
    /// second layer of the same mod. Added in API 1.1.
    pub register_camera: extern "C" fn(
        me: UmiModHandle,
        mode: UmiServiceMode,
        step: Option<UmiCameraFn>,
        user: *mut c_void,
    ) -> UmiStatus,
    /// Runs the inner camera layers (and the built-in camera) once, like
    /// `physics_next`. Added in API 1.1.
    pub camera_next: extern "C" fn(cx: *mut UmiCameraCx) -> UmiStatus,
    /// Copies up to `capacity` entities of the render-thread snapshot (at most
    /// 256, nearest first, the local player excluded) into `out` and stores the
    /// number available in `count`. Only on the render thread inside one of the
    /// mod's callbacks, else `UNSUPPORTED`; `UNAVAILABLE` outside a world. The
    /// strings stay valid until the callback returns. Added in API 1.1.
    pub world_entities_snapshot: extern "C" fn(
        me: UmiModHandle,
        out: *mut UmiEntity,
        capacity: usize,
        count: *mut usize,
    ) -> UmiStatus,
    /// Adds the outline of a rectangle to the widget being drawn, one GUI
    /// pixel thick. Added in API 1.1.
    pub hud_outline: extern "C" fn(
        hud: *mut UmiHudCx,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: u32,
        alpha: f32,
    ) -> UmiStatus,
    /// Adds a line from `(x1, y1)` to `(x2, y2)`; `thickness` in GUI pixels,
    /// clamped to 0.5..=8. Added in API 1.1.
    pub hud_segment: extern "C" fn(
        hud: *mut UmiHudCx,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        color: u32,
        alpha: f32,
        thickness: f32,
    ) -> UmiStatus,
    /// Declares the category `key` (during `umi_mod_init` only): a tab of the
    /// mods menu named `label`, shown once a module uses it. Tabs of different
    /// mods with the same label are merged. `DENIED` past 2 categories,
    /// `CONFLICT` for a key already used. Added in API 1.2.
    pub register_category: extern "C" fn(me: UmiModHandle, key: UmiStr, label: UmiStr) -> UmiStatus,
    /// Declares a module (during `umi_mod_init` only): a card of its own with a
    /// switch, in the tab of its category. `INVALID_ARGUMENT` for an unknown
    /// category, `DENIED` past 16 modules, `CONFLICT` for a key already used.
    /// Added in API 1.2.
    pub register_module: extern "C" fn(me: UmiModHandle, def: *const UmiModuleDef) -> UmiStatus,
    /// Like `register_setting`, on the card of `module` (empty: the mod's own
    /// card). Keys stay unique across the whole mod. Added in API 1.2.
    pub register_setting_in:
        extern "C" fn(me: UmiModHandle, module: UmiStr, def: *const UmiSettingDef) -> UmiStatus,
    /// Declares a button on the card of `module` (empty: the mod's own card),
    /// during `umi_mod_init` only: `label` on the left, a button reading `text`
    /// on the right. A click sends `BUTTON_PRESSED` to this mod. Its key shares
    /// the namespace of the settings. Added in API 1.2.
    pub register_button: extern "C" fn(
        me: UmiModHandle,
        module: UmiStr,
        key: UmiStr,
        label: UmiStr,
        text: UmiStr,
    ) -> UmiStatus,
    /// Ties the widget or post-process pass `key` (`kind`: `UMI_ATTACH_*`) to
    /// `module`, during `umi_mod_init` only: it is drawn only while the module
    /// is on. `CONFLICT` for something already attached. Added in API 1.2.
    pub module_attach:
        extern "C" fn(me: UmiModHandle, module: UmiStr, kind: u32, key: UmiStr) -> UmiStatus,
    /// Stores the player's switch of `module` (1 on, 0 off) in `out`; callable
    /// from any thread at any time. Added in API 1.2.
    pub module_enabled: extern "C" fn(me: UmiModHandle, module: UmiStr, out: *mut u8) -> UmiStatus,
    /// Called by a running `render_camera` layer: the player's movement keys and
    /// mouse look go to the camera only, from the next frame on, instead of
    /// moving and turning the player. The request lasts one frame, so a layer
    /// calls it on every frame it wants the input; once no layer asks (or the
    /// mod is switched off or fails), the player gets the input back. `DENIED`
    /// for a `cx` that is not the running camera layer's. Added in API 1.3.
    pub camera_capture: extern "C" fn(cx: *mut UmiCameraCx) -> UmiStatus,
    /// Fills `out` with the local player, as `world_entities_snapshot` fills an
    /// entity of the snapshot, with the same rules (render thread, inside one
    /// of the mod's callbacks). The strings stay valid until the callback
    /// returns. Added in API 1.4.
    pub world_local_player: extern "C" fn(me: UmiModHandle, out: *mut UmiEntity) -> UmiStatus,
    /// Adds a circle centred on `(x, y)` to the widget being drawn: filled when
    /// `thickness <= 0`, else a ring that many GUI pixels wide (at most 8).
    /// Added in API 1.4.
    pub hud_circle: extern "C" fn(
        hud: *mut UmiHudCx,
        x: f32,
        y: f32,
        radius: f32,
        color: u32,
        alpha: f32,
        thickness: f32,
    ) -> UmiStatus,
    /// Adds a filled convex polygon of `count` points (3 to 64) given as
    /// `x0, y0, x1, y1, …` in widget pixels. Added in API 1.4.
    pub hud_polygon: extern "C" fn(
        hud: *mut UmiHudCx,
        points: *const f32,
        count: usize,
        color: u32,
        alpha: f32,
    ) -> UmiStatus,
    /// Clips the free items added next (cells, labels, rectangles, segments,
    /// circles, polygons; not the stacked lines) to the rectangle, within the
    /// enclosing clip. `DENIED` past 8 nested clips. Added in API 1.4.
    pub hud_clip_push:
        extern "C" fn(hud: *mut UmiHudCx, x: f32, y: f32, width: f32, height: f32) -> UmiStatus,
    /// Ends the innermost clip; `INVALID_ARGUMENT` when none is open. Clips
    /// still open when the draw returns are closed. Added in API 1.4.
    pub hud_clip_pop: extern "C" fn(hud: *mut UmiHudCx) -> UmiStatus,
    /// Declares a world layer `key` (during `umi_mod_init` only), drawn by
    /// `draw` each frame in a world while the mod is enabled. `DENIED` past 4
    /// layers, `CONFLICT` for a key already used. Added in API 1.4.
    pub register_world_layer: extern "C" fn(
        me: UmiModHandle,
        key: UmiStr,
        draw: Option<UmiWorldDrawFn>,
        user: *mut c_void,
    ) -> UmiStatus,
    /// Adds a line between two world points; `thickness` in GUI pixels
    /// (0.05 to 8), `flags`: `UMI_WORLD_THROUGH_WALLS`. Added in API 1.4.
    pub world_line: extern "C" fn(
        world: *mut UmiWorldCx,
        x1: f64,
        y1: f64,
        z1: f64,
        x2: f64,
        y2: f64,
        z2: f64,
        color: u32,
        alpha: f32,
        thickness: f32,
        flags: u32,
    ) -> UmiStatus,
    /// Adds the box between two corners: its 12 edges, or its 6 faces with
    /// `UMI_WORLD_FILL`. Added in API 1.4.
    pub world_box: extern "C" fn(
        world: *mut UmiWorldCx,
        min_x: f64,
        min_y: f64,
        min_z: f64,
        max_x: f64,
        max_y: f64,
        max_z: f64,
        color: u32,
        alpha: f32,
        flags: u32,
    ) -> UmiStatus,
    /// Adds a filled convex polygon of `count` world points (3 to 64) given as
    /// `x0, y0, z0, x1, …`. Added in API 1.4.
    pub world_polygon: extern "C" fn(
        world: *mut UmiWorldCx,
        points: *const f64,
        count: usize,
        color: u32,
        alpha: f32,
        flags: u32,
    ) -> UmiStatus,
    /// Marks the entity `entity` (a server id) for the entity mask of the post
    /// passes, with a colour and an opacity; `UMI_WORLD_THROUGH_WALLS` keeps
    /// the parts behind blocks. Added in API 1.4.
    pub world_highlight: extern "C" fn(
        world: *mut UmiWorldCx,
        entity: i32,
        color: u32,
        alpha: f32,
        flags: u32,
    ) -> UmiStatus,
    /// Presses the attack or use binding (`UMI_INPUT_ACTION_*`) `count` times
    /// (1 to `UMI_MAX_INPUT_PRESSES`), as the player clicking: the game thread
    /// clicks once per press in its next tick. Any thread; `DENIED` without the
    /// `input` permission or while the mod is not enabled, `UNAVAILABLE` while
    /// the game does not own the input, `BUSY` when the queue is full. Added in
    /// API 1.5.
    pub input_press: extern "C" fn(me: UmiModHandle, action: u32, count: u32) -> UmiStatus,
    /// Drops the presses of `action` not sent to the game thread yet, the
    /// player's included, without a release. Same rules as `input_press`.
    /// Added in API 1.5.
    pub input_clear_press: extern "C" fn(me: UmiModHandle, action: u32) -> UmiStatus,
    /// Turns the player's look by `yaw` and `pitch` degrees (positive turns
    /// right and looks down), through the next input update, so the server
    /// sees it. Each within ±180. Same rules as `input_press`. Added in API 1.5.
    pub input_add_look: extern "C" fn(me: UmiModHandle, yaw: f32, pitch: f32) -> UmiStatus,
    /// Sets the size, opacity and model `target` is drawn with, or removes
    /// them when `look` is null. Any thread; `DENIED` without the `appearance`
    /// permission or while the mod is not enabled, `INVALID_ARGUMENT` for a
    /// bad target or value, `BUSY` past the mod's targets. Added in API 1.7.
    pub look_body: extern "C" fn(
        me: UmiModHandle,
        target: *const UmiLookTarget,
        look: *const UmiBodyLook,
    ) -> UmiStatus,
    /// Sets the name tag (`UMI_TAG_MAIN`) or an extra line (`UMI_TAG_ABOVE`,
    /// `UMI_TAG_BELOW`) of `target`, or removes it when `look` is null. Same
    /// rules as `look_body`. Added in API 1.7.
    pub look_tag: extern "C" fn(
        me: UmiModHandle,
        target: *const UmiLookTarget,
        slot: u32,
        look: *const UmiTagLook,
    ) -> UmiStatus,
    /// Sets the item drawn in slot `UMI_LOOK_SLOT_*` of `target`, or removes
    /// it when `look` is null. Same rules as `look_body`. Added in API 1.7.
    pub look_item: extern "C" fn(
        me: UmiModHandle,
        target: *const UmiLookTarget,
        slot: u32,
        look: *const UmiItemLook,
    ) -> UmiStatus,
    /// Forgets every look of the mod. `DENIED` without `appearance`. Added in
    /// API 1.7.
    pub look_clear: extern "C" fn(me: UmiModHandle) -> UmiStatus,
    /// Sets the button of `slot` (`UMI_SCREEN_*`) to legacy text `label` (at
    /// most 64 UTF-16 units) and the mod's `key` (1 to 64 bytes); an empty
    /// label gives the slot back. A click sends `BUTTON_PRESSED` to this mod
    /// with module `UMI_SCREEN_BUTTON_MODULE`. Any thread; `DENIED` while the
    /// mod is not enabled, `INVALID_ARGUMENT` for a bad slot, key or label.
    /// Added in API 1.8.
    pub screen_button:
        extern "C" fn(me: UmiModHandle, slot: u32, key: UmiStr, label: UmiStr) -> UmiStatus,
    /// Draws the sky, fog, clouds and light of `dimension` (`-1`, `0`, `1`)
    /// instead of the server's, or the server's again for
    /// `UMI_WORLD_ENV_NONE`. Any thread; `DENIED` without the `appearance`
    /// permission or while the mod is not enabled, `INVALID_ARGUMENT` for
    /// another value. Added in API 1.8.
    pub world_env: extern "C" fn(me: UmiModHandle, dimension: i32) -> UmiStatus,
    /// Sets the mod's inline glyph set, replacing the one before, or removes
    /// it when `set` is null. The host copies the images and sequences. Any
    /// thread, also during `init`; `DENIED` once the mod has failed,
    /// `INVALID_ARGUMENT` for a bad marker, image, glyph or metric. Added in
    /// API 1.9.
    pub glyph_set: extern "C" fn(me: UmiModHandle, set: *const UmiGlyphSet) -> UmiStatus,
    /// Sets the mod's name tag frames, replacing the ones before; `count` 0
    /// removes them. `frames` points to `count` frames, at most
    /// `UMI_TAG_FRAMES_MAX`; the host copies them. A tag look names one with
    /// `frame_image`. Any thread, also during `init`; `DENIED` once the mod has
    /// failed, `INVALID_ARGUMENT` for a bad count, size, cut, scale or anchor.
    /// Added in API 1.10.
    pub tag_frames:
        extern "C" fn(me: UmiModHandle, frames: *const UmiTagFrame, count: u32) -> UmiStatus,
}

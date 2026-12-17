// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `Mod` trait and the context handed to it during `init`.

use core::ffi::c_void;

use umicraft_modapi_sys::{UmiHost, UmiModHandle, UmiMode, UmiServiceMode, UmiStatus};

use crate::camera::CameraHandler;
use crate::event::{Control, Event};
use crate::ffi::{
    camera_trampoline, command_trampoline, draw_trampoline, physics_trampoline, trampoline,
    world_draw_trampoline, CommandHandler, DrawHandler, Handler, OwnedUser, PhysicsHandler,
    WorldDrawHandler,
};
use crate::host::utf8;
use crate::menu::Card;
use crate::post::key_too_long;
use crate::{
    Camera, Chat, Controller, Glyphs, Hud, Logger, Looks, ModError, Packets, Physics, Placement,
    PostPass, Screen, Setting, World, WorldCx,
};

/// A mod: built once by the host, told when it is shut down.
pub trait Mod: Send + Sized + 'static {
    /// Builds the mod and registers its handlers. An `Err` makes the host
    /// refuse to load the mod; handlers registered before it are dropped.
    fn init(cx: &mut InitCx<'_>) -> Result<Self, ModError>;

    /// Called once before the library is unloaded, while handlers are still
    /// alive. The default does nothing.
    fn shutdown(&mut self) {}
}

/// What a mod may do during [`Mod::init`]; it is only valid for that call.
///
/// Settings, widgets, key bindings, commands, tabs and modules can only be
/// declared here: the host refuses them afterwards. Keys follow `^[a-z][a-z0-9_]{0,63}$`,
/// command names `^[a-z][a-z0-9_-]{0,31}$`.
#[derive(Debug)]
pub struct InitCx<'a> {
    host: &'a UmiHost,
    me: UmiModHandle,
    owned: Vec<OwnedUser>,
}

impl<'a> InitCx<'a> {
    pub(crate) fn new(host: &'a UmiHost, me: UmiModHandle) -> Self {
        Self {
            host,
            me,
            owned: Vec::new(),
        }
    }

    pub(crate) fn into_owned(self) -> Vec<OwnedUser> {
        self.owned
    }

    pub(crate) fn host(&self) -> &'a UmiHost {
        self.host
    }

    pub(crate) fn me(&self) -> UmiModHandle {
        self.me
    }

    /// A logger that stays valid after `init` returns.
    pub fn logger(&self) -> Logger {
        Logger
    }

    /// A handle for printing local chat lines, valid after `init` returns.
    pub fn chat(&self) -> Chat {
        Chat
    }

    /// A handle for injecting packets, valid after `init` returns. Using it
    /// needs `network_packets = true` in `mod.toml`.
    pub fn packets(&self) -> Packets {
        Packets
    }

    /// A handle for changing how entities are drawn (API 1.7), valid after
    /// `init` returns. Using it needs `appearance = true` in `mod.toml`.
    pub fn looks(&self) -> Looks {
        Looks
    }

    /// A handle for the screen buttons and the world environment (API 1.8),
    /// valid after `init` returns. The world environment needs
    /// `appearance = true` in `mod.toml`.
    pub fn screen(&self) -> Screen {
        Screen
    }

    /// A handle for the mod's inline glyph set (API 1.9), usable already
    /// during `init`.
    pub fn glyphs(&self) -> Glyphs {
        Glyphs
    }

    /// A handle for pressing the attack and use bindings and turning the look
    /// (API 1.5), valid after `init` returns. Using it needs `input = true` in
    /// `mod.toml`.
    pub fn input(&self) -> Controller {
        Controller
    }

    /// A handle for reading blocks and entities, valid after `init` returns.
    /// The host only answers on the game thread inside a callback.
    pub fn world(&self) -> World {
        World
    }

    /// Adds a post-process pass over the picture of the world.
    ///
    /// `wgsl` is the mod's fragment shader: an `fs_main` plus helpers, written
    /// against the host's prelude (`umi_scene`, `umi_sampler`, `umi.params`,
    /// `UmiVertexOut`). The host validates it with naga before accepting it.
    /// `label` is shown to the player. See `docs/modding/post.md` for the full
    /// contract. No permission is needed.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] with `INVALID_ARGUMENT` for an invalid key or
    /// a shader that breaks the contract (the naga message is in the log), and
    /// with `CONFLICT` for a key this mod already used.
    pub fn post_pass(&mut self, key: &str, label: &str, wgsl: &str) -> Result<PostPass, ModError> {
        let pass = PostPass::new(key).ok_or_else(key_too_long)?;
        ModError::check((self.host.register_post_pass)(
            self.me,
            utf8(key),
            utf8(label),
            utf8(wgsl),
        ))?;
        Ok(pass)
    }

    /// Watches events of type `E`; lower `priority` runs first.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] when the host rejects the subscription.
    pub fn observe<E: Event>(
        &mut self,
        priority: i32,
        mut handler: impl FnMut(&E) + Send + 'static,
    ) -> Result<(), ModError> {
        self.subscribe::<E>(
            UmiMode::OBSERVE,
            priority,
            Box::new(move |event, _control| handler(event)),
        )
    }

    /// Takes part in events of type `E`: the handler may [`Control::cancel`]
    /// them when the event allows it. Lower `priority` runs first.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] when the host rejects the subscription.
    pub fn intercept<E: Event>(
        &mut self,
        priority: i32,
        handler: impl FnMut(&mut E, &mut Control) + Send + 'static,
    ) -> Result<(), ModError> {
        self.subscribe::<E>(UmiMode::INTERCEPT, priority, Box::new(handler))
    }

    /// Declares an on/off setting on the mod's own card in the mods menu.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] for an invalid or duplicate `key`.
    pub fn toggle(
        &mut self,
        key: &'static str,
        label: &str,
        default: bool,
    ) -> Result<Setting<bool>, ModError> {
        Card::new(self, None).toggle(key, label, default)
    }

    /// Declares a number in `[min, max]` moved by `step`.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] for an invalid or duplicate `key`, a
    /// non-positive `step` or a `default` outside the range.
    pub fn slider(
        &mut self,
        key: &'static str,
        label: &str,
        min: f32,
        max: f32,
        step: f32,
        default: f32,
    ) -> Result<Setting<f32>, ModError> {
        Card::new(self, None).slider(key, label, min, max, step, default)
    }

    /// Declares a choice among `options`; the value is the selected index.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] for an invalid or duplicate `key`, no
    /// options or a `default_index` past the last one.
    pub fn choice(
        &mut self,
        key: &'static str,
        label: &str,
        options: &[&str],
        default_index: u32,
    ) -> Result<Setting<u32>, ModError> {
        Card::new(self, None).choice(key, label, options, default_index)
    }

    /// Declares a colour, `0xRRGGBB`.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] for an invalid or duplicate `key`.
    pub fn color(
        &mut self,
        key: &'static str,
        label: &str,
        default: u32,
    ) -> Result<Setting<u32>, ModError> {
        Card::new(self, None).color(key, label, default)
    }

    /// Declares a HUD widget the player can move and scale; `draw` runs on
    /// the render thread every frame while the mod is enabled and must be
    /// quick (the host budgets it).
    ///
    /// ```ignore
    /// cx.hud_widget("clock", "Clock", Placement::new(Anchor::TopLeft), |hud| {
    ///     hud.line("hello", 0xFFFFFF);
    /// })?;
    /// ```
    ///
    /// # Errors
    /// [`ModError::HostRefused`] for an invalid or duplicate `key`.
    pub fn hud_widget(
        &mut self,
        key: &str,
        label: &str,
        placement: Placement,
        draw: impl FnMut(&mut Hud<'_>) + Send + 'static,
    ) -> Result<(), ModError> {
        let draw: DrawHandler = Box::new(draw);
        let (host, me) = (self.host, self.me);
        self.keep(draw, |user| {
            (host.register_hud_widget)(
                me,
                utf8(key),
                utf8(label),
                placement.to_raw(),
                Some(draw_trampoline),
                user,
            )
        })
    }

    /// Declares a world layer (API 1.4): `draw` runs on the render thread once per
    /// frame in a world, after the camera layers, and adds lines, boxes, polygons
    /// and entity marks in world coordinates. It may read
    /// [`World::snapshot`](crate::World::snapshot). At most 4 layers per mod.
    ///
    /// ```ignore
    /// let world = cx.world();
    /// cx.world_layer("boxes", move |frame| {
    ///     let _ = world.snapshot(|entity| {
    ///         let [x, y, z] = entity.render_position();
    ///         let half = f64::from(entity.width()) / 2.0;
    ///         let top = y + f64::from(entity.height());
    ///         frame.outline_box([x - half, y, z - half], [x + half, top, z + half], 0xFFFFFF, 1.0, Depth::Tested);
    ///         true
    ///     });
    /// })?;
    /// ```
    ///
    /// # Errors
    /// [`ModError::HostRefused`] for an invalid or duplicate `key`, or past 4
    /// layers.
    pub fn world_layer(
        &mut self,
        key: &str,
        draw: impl FnMut(&mut WorldCx<'_>) + Send + 'static,
    ) -> Result<(), ModError> {
        let draw: WorldDrawHandler = Box::new(draw);
        let (host, me) = (self.host, self.me);
        self.keep(draw, |user| {
            (host.register_world_layer)(me, utf8(key), Some(world_draw_trampoline), user)
        })
    }

    /// Declares a key binding listed on the controls page under the mod's
    /// name. `default_binding` is a key name such as `"KeyH"` or `"Mouse4"`,
    /// or empty for unbound. A press arrives as [`KeyPressed`](crate::KeyPressed)
    /// to this mod only.
    ///
    /// # Errors
    /// [`ModError::HostRefused`] for an invalid or duplicate `key`.
    pub fn key(&mut self, key: &str, label: &str, default_binding: &str) -> Result<(), ModError> {
        let status =
            (self.host.register_key)(self.me, utf8(key), utf8(label), utf8(default_binding));
        ModError::check(status)
    }

    /// Declares the client command `/<name>`; the line never reaches the
    /// server. `run` gets the text after the name and returns `Err` to make
    /// the host report the failure (the error text is not shown).
    ///
    /// # Errors
    /// [`ModError::HostRefused`] for an invalid name or one another mod took.
    pub fn command(
        &mut self,
        name: &str,
        usage: &str,
        run: impl FnMut(&str) -> Result<(), ModError> + Send + 'static,
    ) -> Result<(), ModError> {
        let run: CommandHandler = Box::new(run);
        let (host, me) = (self.host, self.me);
        self.keep(run, |user| {
            (host.register_command)(me, utf8(name), utf8(usage), Some(command_trampoline), user)
        })
    }

    /// Wraps the player's movement step: `layer` runs around the inner layers
    /// and the built-in step, which it reaches with [`Physics::next`].
    ///
    /// Needs `movement = true` and `wraps = ["player_physics"]` in `mod.toml`.
    /// `layer` runs on the game thread under a time budget, and again for past
    /// ticks when the server corrects the position, so keep it a function of
    /// the state and input. A wrapper that leaves the state untouched leaves
    /// the vanilla step bit for bit as it was. An `Err` fails the mod.
    ///
    /// ```ignore
    /// cx.wrap_physics(|physics| {
    ///     physics.next()?;
    ///     let [x, y, z] = physics.state().velocity();
    ///     physics.state_mut().set_velocity([x, y * 0.9, z]);
    ///     Ok(())
    /// })?;
    /// ```
    ///
    /// # Errors
    /// [`ModError::HostRefused`]: `DENIED` without the permission or the
    /// `wraps` entry, `CONFLICT` for a second layer of this mod.
    pub fn wrap_physics(
        &mut self,
        layer: impl FnMut(&mut Physics<'_>) -> Result<(), ModError> + Send + 'static,
    ) -> Result<(), ModError> {
        self.register_physics(UmiServiceMode::WRAP, Box::new(layer))
    }

    /// Replaces the built-in movement step with `layer`; at most one mod may.
    ///
    /// Needs `movement = true` and `replaces = ["player_physics"]` in
    /// `mod.toml`. Same call rules as [`wrap_physics`](Self::wrap_physics), but
    /// [`Physics::next`] is refused: there is nothing inside to run.
    ///
    /// # Errors
    /// [`ModError::HostRefused`]: `DENIED` without the permission or the
    /// `replaces` entry, `CONFLICT` for a second layer of this mod.
    pub fn replace_physics(
        &mut self,
        layer: impl FnMut(&mut Physics<'_>) -> Result<(), ModError> + Send + 'static,
    ) -> Result<(), ModError> {
        self.register_physics(UmiServiceMode::REPLACE, Box::new(layer))
    }

    fn register_physics(
        &mut self,
        mode: UmiServiceMode,
        layer: PhysicsHandler,
    ) -> Result<(), ModError> {
        let (host, me) = (self.host, self.me);
        self.keep(layer, |user| {
            (host.register_physics)(me, mode, Some(physics_trampoline), user)
        })
    }

    /// Wraps the placement of the camera of every frame with `layer` (API 1.1).
    ///
    /// Needs `camera = true` and `wraps = ["render_camera"]` in `mod.toml`. The
    /// layer runs on the render thread once per drawn frame, within a time
    /// budget, after the client placed its camera; [`Camera::next`] runs the
    /// layers inside this one. The player does not move: only what is drawn
    /// does.
    ///
    /// # Errors
    /// [`ModError::HostRefused`]: `DENIED` without the permission or the
    /// `wraps` entry, `CONFLICT` for a second layer of this mod.
    pub fn wrap_camera(
        &mut self,
        layer: impl FnMut(&mut Camera<'_>) -> Result<(), ModError> + Send + 'static,
    ) -> Result<(), ModError> {
        self.register_camera(UmiServiceMode::WRAP, Box::new(layer))
    }

    /// Replaces the placement of the camera with `layer`; at most one mod may.
    ///
    /// Needs `camera = true` and `replaces = ["render_camera"]` in `mod.toml`.
    /// The camera the layer receives is the client's; [`Camera::next`] is
    /// refused.
    ///
    /// # Errors
    /// [`ModError::HostRefused`]: `DENIED` without the permission or the
    /// `replaces` entry, `CONFLICT` for a second layer of this mod.
    pub fn replace_camera(
        &mut self,
        layer: impl FnMut(&mut Camera<'_>) -> Result<(), ModError> + Send + 'static,
    ) -> Result<(), ModError> {
        self.register_camera(UmiServiceMode::REPLACE, Box::new(layer))
    }

    fn register_camera(
        &mut self,
        mode: UmiServiceMode,
        layer: CameraHandler,
    ) -> Result<(), ModError> {
        let (host, me) = (self.host, self.me);
        self.keep(layer, |user| {
            (host.register_camera)(me, mode, Some(camera_trampoline), user)
        })
    }

    fn subscribe<E: Event>(
        &mut self,
        mode: UmiMode,
        priority: i32,
        handler: Handler<E>,
    ) -> Result<(), ModError> {
        let (host, me) = (self.host, self.me);
        self.keep(handler, |user| {
            (host.subscribe)(me, E::ID, mode, priority, Some(trampoline::<E>), user)
        })
    }

    /// Hands `value` to the host as a `user` pointer through `register` and
    /// keeps it alive until shutdown, or frees it at once when the host
    /// refuses (it did not keep the pointer).
    fn keep<T: Send + 'static>(
        &mut self,
        value: T,
        register: impl FnOnce(*mut c_void) -> UmiStatus,
    ) -> Result<(), ModError> {
        let owned = OwnedUser::new(value);
        ModError::check(register(owned.user()))?;
        self.owned.push(owned);
        Ok(())
    }
}

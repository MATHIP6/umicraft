// SPDX-License-Identifier: MIT OR Apache-2.0

//! The player-facing side of [`ModHost`]: what the client's menus, HUD, controls
//! page and chat need from the loaded mods (F3.4, ADR-0086).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crossbeam_channel::Receiver;
use umicraft_builtin_mods::{HudPlacement, SettingValue};

use super::ModHost;
use crate::error::ConfigureError;
use crate::events::{ButtonPressed, ModuleToggled};
use crate::glyphs::{merge_glyph_sets, GlyphSet};
use crate::input::InputQueue;
use crate::looks::{LookTable, LooksStamp};
use crate::manifest::ModId;
use crate::packets::PacketOutbox;
use crate::ui::commands::CommandTable;
use crate::ui::config::ExternalModConfig;
use crate::ui::hud::DrawnWidget;
use crate::ui::view::{KeyBinding, ModView};

impl ModHost {
    /// Rebuilds `table` from the entity looks of the enabled mods (API 1.7) when a
    /// look changed or a mod was switched since `stamp`, which it then updates.
    /// Returns whether it rebuilt the table. Called once per frame by the client:
    /// without a change it only reads a counter and the mods' switches.
    pub fn looks(&self, stamp: &mut LooksStamp, table: &mut LookTable) -> bool {
        let mut enabled = DefaultHasher::new();
        for loaded in &self.mods {
            loaded.context.is_enabled().hash(&mut enabled);
        }
        let now = LooksStamp::new(self.shared.looks_generation(), enabled.finish());
        if now == *stamp {
            return false;
        }
        *stamp = now;
        table.rebuild(self.mods.iter().map(|loaded| &*loaded.context));
        true
    }

    /// The inline glyph sets to draw (API 1.9, ADR-0112), when a set changed or a
    /// mod was switched since `stamp`, which it then updates; `None` without a
    /// change. Sets of enabled mods only, in load order, merged by
    /// [`merge_glyph_sets`]. Called once per frame by the client.
    pub fn glyph_sets(&self, stamp: &mut LooksStamp) -> Option<Vec<Arc<GlyphSet>>> {
        let mut enabled = DefaultHasher::new();
        for loaded in &self.mods {
            loaded.context.is_enabled().hash(&mut enabled);
        }
        let now = LooksStamp::new(self.shared.glyphs_generation(), enabled.finish());
        if now == *stamp {
            return None;
        }
        *stamp = now;
        Some(merge_glyph_sets(
            self.mods
                .iter()
                .filter(|loaded| loaded.context.is_enabled())
                .filter_map(|loaded| loaded.context.glyphs.get()),
        ))
    }

    /// Forgets the entity looks, screen buttons and world environments of every
    /// mod: they belong to the server of the session that ended (ADR-0110,
    /// ADR-0111).
    pub fn forget_looks(&self) {
        for loaded in &self.mods {
            loaded.context.looks.clear();
            loaded.context.screen.clear();
        }
        self.shared.bump_looks();
    }

    /// Every loaded mod as the mods menu shows it, in load order. Includes mods the
    /// player switched off and mods that failed.
    pub fn mods(&self) -> impl Iterator<Item = ModView<'_>> {
        self.mods
            .iter()
            .map(|m| ModView::new(&m.manifest, &m.sha256, &m.context))
    }

    /// The key bindings of every mod that has not failed, for the controls page.
    /// A switched-off mod is listed too so the player can rebind it beforehand;
    /// `KeyPressed` only reaches an enabled one.
    pub fn key_bindings(&self) -> impl Iterator<Item = KeyBinding<'_>> {
        self.mods
            .iter()
            .filter(|m| !m.context.is_failed())
            .flat_map(|m| ModView::new(&m.manifest, &m.sha256, &m.context).keys())
    }

    /// Calls the draw function of every widget of every enabled mod.
    ///
    /// Render thread, once per frame. Each call is budgeted ([`HUD_BUDGET`]); a mod
    /// whose draw function fails or overruns for too long is failed and skipped from
    /// then on. Read the result with [`visit_widgets`](Self::visit_widgets).
    ///
    /// [`HUD_BUDGET`]: crate::HUD_BUDGET
    pub fn draw_widgets(&self) {
        for loaded in &self.mods {
            loaded.context.draw_widgets();
        }
    }

    /// Runs the world layers of every enabled mod, in load order, into `out`,
    /// which is cleared first (API 1.4).
    ///
    /// Render thread, once per frame in a world, after the camera layers. Budgeted
    /// like the widgets; the caps of each mod are in [`WorldDraw`]'s module.
    ///
    /// [`WorldDraw`]: crate::WorldDraw
    pub fn draw_world_layers(&self, out: &mut crate::WorldDraw) {
        out.clear();
        for loaded in &self.mods {
            loaded.context.draw_world_layers(out);
        }
    }

    /// Lends each widget of each enabled mod, as drawn by the last
    /// [`draw_widgets`](Self::draw_widgets), to `visit`.
    ///
    /// A visitor instead of a returned `Vec` because the content buffers are reused
    /// from frame to frame: borrowing them keeps a frame with foreign widgets free of
    /// allocations once the buffers have grown. `visit` must not call back into the
    /// host.
    pub fn visit_widgets(&self, mut visit: impl FnMut(DrawnWidget<'_>)) {
        for loaded in &self.mods {
            loaded.context.visit_widgets(&mut visit);
        }
    }

    /// The command table for the game thread: `Send + Clone`.
    pub fn commands(&self) -> CommandTable {
        self.shared.commands()
    }

    /// The receiving end of the local chat lines mods print. The client drains it on
    /// the render thread and shows each line as local chat.
    pub fn chat_outbox(&self) -> Receiver<String> {
        self.shared.chat_outbox()
    }

    /// The packets mods injected with `packet_send`, for the network thread to drain.
    pub fn packet_outbox(&self) -> PacketOutbox {
        PacketOutbox::new(self.shared.packet_inbox())
    }

    /// The input requests mods queued with `input_*`, for the window to apply
    /// before each input update (API 1.5).
    pub fn input_queue(&self) -> InputQueue {
        InputQueue::new(self.shared.input_inbox())
    }

    /// Records whether the game owns the input (no screen open, mouse captured, in a
    /// world); while it does not, the input functions answer `UNAVAILABLE`.
    pub fn set_game_focus(&self, on: bool) {
        self.shared.set_game_focus(on);
    }

    /// Turns server-compat mode on or off: while on, a mod that declared
    /// `network_packets` or `movement` is not enabled. Takes effect at once on every
    /// thread, because handlers consult the state per call.
    pub fn set_server_compat(&self, on: bool) {
        self.shared.set_server_compat(on);
    }

    /// Whether server-compat mode is on.
    pub fn server_compat(&self) -> bool {
        self.shared.server_compat()
    }

    /// The current choices of mod `id`, for saving; `None` for an unknown mod.
    pub fn config(&self, id: &ModId) -> Option<ExternalModConfig> {
        self.context(id).map(|context| context.config())
    }

    /// Applies saved choices to mod `id` (sanitised; unknown keys are kept for the
    /// next [`config`](Self::config)).
    ///
    /// # Errors
    ///
    /// [`ConfigureError::UnknownMod`] for an id that is not loaded.
    pub fn apply_config(
        &self,
        id: &ModId,
        config: &ExternalModConfig,
    ) -> Result<(), ConfigureError> {
        self.configure(id, |context| {
            context.apply_config(config);
            Ok(())
        })
    }

    /// Changes a setting of mod `id`; the value is sanitised.
    ///
    /// # Errors
    ///
    /// [`ConfigureError`] for an unknown mod or setting key.
    pub fn set_setting(
        &self,
        id: &ModId,
        key: &str,
        value: &SettingValue,
    ) -> Result<(), ConfigureError> {
        self.configure(id, |context| context.set_setting(key, value))
    }

    /// Moves a widget of mod `id`; the scale is clamped.
    ///
    /// # Errors
    ///
    /// [`ConfigureError`] for an unknown mod or widget key.
    pub fn set_placement(
        &self,
        id: &ModId,
        widget: &str,
        placement: HudPlacement,
    ) -> Result<(), ConfigureError> {
        self.configure(id, |context| context.set_placement(widget, placement))
    }

    /// Binds a key binding of mod `id` to the key named `binding` (empty: unbound).
    ///
    /// # Errors
    ///
    /// [`ConfigureError`] for an unknown mod or key-binding id.
    pub fn set_key(&self, id: &ModId, key: &str, binding: &str) -> Result<(), ConfigureError> {
        self.configure(id, |context| context.set_key(key, binding))
    }

    /// Switches module `module` of mod `id` on or off (API 1.2). Returns the
    /// [`ModuleToggled`] event to dispatch on the render bus when the switch changed,
    /// `None` when it already was in that state.
    ///
    /// # Errors
    ///
    /// [`ConfigureError`] for an unknown mod or module.
    pub fn set_module(
        &self,
        id: &ModId,
        module: &str,
        on: bool,
    ) -> Result<Option<ModuleToggled>, ConfigureError> {
        let context = self.known(id)?;
        let changed = context.set_module(module, on)?;
        Ok(changed.then(|| ModuleToggled::new(id.clone(), module, on)))
    }

    /// The [`ButtonPressed`] event for a click on button `key` of mod `id` (API 1.2),
    /// to dispatch on the render bus.
    ///
    /// # Errors
    ///
    /// [`ConfigureError`] for an unknown mod, or a key that is not a button.
    pub fn press_button(&self, id: &ModId, key: &str) -> Result<ButtonPressed, ConfigureError> {
        let module = self.known(id)?.button_module(key)?;
        Ok(ButtonPressed::new(id.clone(), &module, key))
    }

    fn known(&self, id: &ModId) -> Result<&crate::ModContext, ConfigureError> {
        self.context(id)
            .ok_or_else(|| ConfigureError::UnknownMod(id.clone()))
    }

    fn configure(
        &self,
        id: &ModId,
        change: impl FnOnce(&crate::ModContext) -> Result<(), ConfigureError>,
    ) -> Result<(), ConfigureError> {
        change(self.known(id)?)
    }
}

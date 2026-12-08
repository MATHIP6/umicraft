// SPDX-License-Identifier: MIT OR Apache-2.0

//! The client side of the built-in mods (ADR-0065): owns the [`ModRegistry`] and
//! feeds it once per rendered frame.
//!
//! The window hands over plain data ([`FrameInput`]); this module turns it into the
//! read-only [`ModContext`] the mods see, so no mod ever reaches into the client.
//! It counts the clicks between two frames because the mods have a single time
//! base, the frame (spec of the ADR: "per frame, not per tick").

use umicraft_assets::capes::CapeProvider;
use umicraft_builtin_mods::{
    mods, ArmorPiece, CombatInfo, EffectInfo, History, HudWidget, KeyState, ModContext, ModInput,
    ModRegistry, ModsConfig, RegistryError, MAX_EFFECTS,
};
use umicraft_core::events::EventBus;
use umicraft_game::legacy::LegacyAnimations;
use umicraft_model::entity::BipedStyle;
use umicraft_modhost::{Frame, FrameCamera, FrameFacts};
use umicraft_render::{gui_scale, Camera, MotionBlurSettings, MotionBlurVersion};
use umicraft_ui::menus::{HudEditorOutcome, ModsOutcome};

use crate::debug::better_f3::BetterF3;
use crate::game::CuiPaint;
use crate::input::InputState;
use crate::mods::zoom::ZoomSettings;
use crate::options::ModsOptions;
use crate::scene::entity::{CapeSettings, OwnCape, SkinLayerSettings};

/// The id of the Motion Blur mod, whose settings the renderer is given.
const MOTION_BLUR_ID: &str = "motion_blur";

/// The id of the Fullbright mod, whose switch the renderer is given.
const FULLBRIGHT_ID: &str = "fullbright";

/// The id of the Zoom mod, whose settings the window is given.
const ZOOM_ID: &str = "zoom";

/// The id of the No Hurt Cam mod.
const NO_HURT_CAM_ID: &str = "no_hurt_cam";

/// The id of the 1.7 Animations mod, whose toggles the game thread is given.
const LEGACY_ANIMATIONS_ID: &str = "legacy_animations";
/// The id of the 3D Skin Layers mod, whose settings the entity textures are
/// given.
const SKIN_LAYERS_ID: &str = "skin_layers_3d";
/// The part toggles of the 3D Skin Layers mod with their skin-part bits.
const SKIN_LAYER_PARTS: [(&str, u8); 6] = [
    ("head", 0x40),
    ("body", 0x02),
    ("left_sleeve", 0x04),
    ("right_sleeve", 0x08),
    ("left_pants", 0x10),
    ("right_pants", 0x20),
];

/// The id of the Capes mod, whose settings the entity textures are given.
const CAPES_ID: &str = "capes";

/// The id of the Better F3 mod.
const BETTER_F3_ID: &str = "better_f3";

/// The setting of the Capes mod that picks the local player's provider.
const CAPES_OWN_SOURCE: &str = "own_source";

/// The id of the WorldEdit CUI mod.
const WORLDEDIT_CUI_ID: &str = "worldedit_cui";

/// Its colour settings, in the order of [`CuiPaint::colors`].
const CUI_COLORS: [&str; 5] = [
    "outline_color",
    "grid_color",
    "first_color",
    "second_color",
    "point_color",
];

/// The settings of the WorldEdit CUI mod (ADR-0107).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CuiSettings {
    /// What the game thread builds the lines with.
    pub paint: CuiPaint,
    /// The line width in pixels.
    pub line_width: f32,
    /// Whether the lines behind blocks show faded.
    pub through_blocks: bool,
}

/// Height of the eye above the feet of a standing player, in blocks (MCP
/// `EntityPlayer.getEyeHeight`), to turn the camera into the feet position.
const EYE_HEIGHT: f64 = 1.62;

/// What the window knows at the start of a frame; everything a mod may see.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrameInput {
    /// Monotonic time in milliseconds.
    pub now_ms: u64,
    /// Frames drawn during the last second.
    pub fps: u32,
    /// Smoothed duration of a frame, in milliseconds.
    pub frame_ms: f32,
    /// The camera (eye) position, in blocks.
    pub eye: [f64; 3],
    /// The camera yaw, in radians.
    pub yaw_radians: f32,
    /// The camera pitch, in radians.
    pub pitch_radians: f32,
    /// Whether the sprint key is held.
    pub sprinting: bool,
    /// The round trip to the server, when measured.
    pub ping_ms: Option<u32>,
    /// The movement keys and mouse buttons held.
    pub keys: KeyState,
    /// The hits dealt and hurts taken so far.
    pub combat: CombatInfo,
    /// The armor worn, helmet first.
    pub armor: [Option<ArmorPiece>; 4],
    /// The item in the hand.
    pub held: Option<ArmorPiece>,
    /// The active potion effects.
    pub effects: [Option<EffectInfo>; MAX_EFFECTS],
}

/// The registry of the built-in mods and the per-frame data it needs.
pub struct ModsRuntime {
    registry: ModRegistry,
    left_clicks: u32,
    right_clicks: u32,
    /// The changes made since the mods menu opened, to undo and redo.
    history: History,
    /// The state when the mods menu opened, which "cancel" goes back to.
    origin: Option<ModsConfig>,
    /// The facts of this frame's [`Frame`] event, built with the context the
    /// built-in mods read and sent once the camera is final.
    pending_frame: Option<FrameFacts>,
}

impl ModsRuntime {
    /// Builds the registry from [`mods::all`] and applies the saved `config`.
    ///
    /// A registry that cannot be built (two mods sharing an id, a bug of the
    /// build) is logged and replaced by an empty one: the game must start anyway.
    #[must_use]
    pub fn new(config: &ModsOptions) -> Self {
        let registry = ModRegistry::new(mods::all()).unwrap_or_else(|error| {
            tracing::error!(%error, "built-in mods disabled");
            ModRegistry::new(Vec::new()).expect("an empty registry has no duplicate id")
        });
        let mut runtime = Self {
            registry,
            left_clicks: 0,
            right_clicks: 0,
            history: History::default(),
            origin: None,
            pending_frame: None,
        };
        runtime.registry.apply_config(config);
        runtime
    }

    /// Counts a click for the next frame: the left button when `left`, else the
    /// right one.
    pub fn note_click(&mut self, left: bool) {
        let counter = if left {
            &mut self.left_clicks
        } else {
            &mut self.right_clicks
        };
        *counter = counter.saturating_add(1);
    }

    /// Updates every enabled mod for this frame and resets the click counters.
    ///
    /// The frame's snapshot is built once: the [`Frame`] event the external mods
    /// (and any Rust module) receive is derived from the very context the built-in
    /// mods read (F3.9), and kept for [`dispatch_frame`](Self::dispatch_frame).
    pub fn update(&mut self, frame: &FrameInput) {
        let ctx = self.context(frame);
        self.left_clicks = 0;
        self.right_clicks = 0;
        self.pending_frame = Some(frame_facts(&ctx));
        self.registry.update(&ctx);
    }

    /// Sends this frame's [`Frame`] event on `bus` with `camera`, the camera the
    /// frame is drawn with: called once the camera is final, so a projection made
    /// with it lands on the pixels the renderer draws (API 1.1, ADR-0094). Does
    /// nothing before [`update`](Self::update) or when nobody listens.
    pub fn dispatch_frame(&mut self, camera: FrameCamera, bus: &mut EventBus) {
        let Some(facts) = self.pending_frame.take() else {
            return;
        };
        if bus.has_subscribers::<Frame>() {
            bus.dispatch(&mut Frame::new(FrameFacts { camera, ..facts }));
        }
    }

    /// The widgets to draw on the HUD, in drawing order.
    pub fn hud_widgets(&self) -> impl Iterator<Item = HudWidget<'_>> {
        self.registry.hud_widgets()
    }

    /// Lets the behaviour mods rewrite the movement keys.
    pub fn apply_input(&mut self, input: &mut ModInput) {
        self.registry.modify_input(input);
    }

    /// [`Self::apply_input`] on the input state the window sends to the game:
    /// only the forward and sprint keys are visible to the mods.
    pub fn apply_to_state(&mut self, state: &mut InputState) {
        let mut input = ModInput {
            forward: state.forward > 0.0,
            sprint: state.sprint,
        };
        let before = input;
        self.apply_input(&mut input);
        if input.forward && !before.forward {
            state.forward = 1.0;
        }
        state.sprint = input.sprint;
    }

    /// Whether a mod changed what it keeps between runs (toggle sprint went on or
    /// off) since the last call: the options are worth saving now.
    pub fn take_state_changed(&mut self) -> bool {
        self.registry.take_state_changed()
    }

    /// The motion blur the renderer is to draw: `None` while the Motion Blur mod
    /// is off, else its version and strength. Read every frame, so a change in
    /// the menu applies at once.
    #[must_use]
    pub fn motion_blur(&self) -> Option<MotionBlurSettings> {
        let blur = self
            .registry
            .mods()
            .find(|view| view.meta.id.as_str() == MOTION_BLUR_ID)?;
        if !blur.enabled {
            return None;
        }
        let version = match blur.settings.text("version") {
            "v1" => MotionBlurVersion::V1,
            "v2" => MotionBlurVersion::V2,
            _ => MotionBlurVersion::V3,
        };
        Some(MotionBlurSettings {
            version,
            strength: blur.settings.number("strength"),
        })
    }

    /// The Zoom mod settings while it is on, `None` while it is off.
    #[must_use]
    pub fn zoom(&self) -> Option<ZoomSettings> {
        let zoom = self
            .registry
            .mods()
            .find(|view| view.meta.id.as_str() == ZOOM_ID)?;
        zoom.enabled.then(|| ZoomSettings {
            factor: zoom.settings.number("factor"),
            smooth: zoom.settings.bool("smooth"),
            scroll: zoom.settings.bool("scroll"),
            slow_mouse: zoom.settings.bool("slow_mouse"),
        })
    }

    /// Whether the No Hurt Cam mod is on: a hit does not tilt the view.
    #[must_use]
    pub fn no_hurt_cam(&self) -> bool {
        self.registry
            .mods()
            .any(|view| view.meta.id.as_str() == NO_HURT_CAM_ID && view.enabled)
    }

    /// The 1.7 animations the game thread is to run: all off while the
    /// 1.7 Animations mod is off, else the ones its toggles select.
    #[must_use]
    pub fn legacy_animations(&self) -> LegacyAnimations {
        self.registry
            .mods()
            .find(|view| view.meta.id.as_str() == LEGACY_ANIMATIONS_ID && view.enabled)
            .map_or_else(LegacyAnimations::default, |view| LegacyAnimations {
                block_hit: view.settings.bool("block_hit"),
                equip: view.settings.bool("equip"),
                sneak_camera: view.settings.bool("sneak_camera"),
                item_position: view.settings.bool("item_position"),
                third_person: view.settings.bool("third_person"),
            })
    }

    /// The pose the renderer draws the players in: the 1.7 one while the
    /// 1.7 Animations mod asks for it (ADR-0079).
    #[must_use]
    pub fn biped_style(&self) -> BipedStyle {
        if self.legacy_animations().third_person {
            BipedStyle::V1_7
        } else {
            BipedStyle::V1_8
        }
    }

    /// The Capes mod settings while it is on, `None` while it is off
    /// (ADR-0081). Read every frame, so a change in the menu applies at once.
    /// A provider's toggle has the provider's key (`CapeProvider::key`); the
    /// own source reads as an [`OwnCape`].
    #[must_use]
    pub fn capes(&self) -> Option<CapeSettings> {
        let capes = self
            .registry
            .mods()
            .find(|view| view.meta.id.as_str() == CAPES_ID && view.enabled)?;
        Some(CapeSettings {
            own: OwnCape::from_key(capes.settings.text(CAPES_OWN_SOURCE)),
            enabled: CapeProvider::ALL.map(|provider| capes.settings.bool(provider.key())),
        })
    }

    /// The Better F3 screen while its mod is on, `None` for the vanilla one.
    #[must_use]
    pub fn better_f3(&self) -> Option<BetterF3> {
        self.registry
            .mods()
            .find(|view| view.meta.id.as_str() == BETTER_F3_ID && view.enabled)
            .map(|view| BetterF3::read(view.settings))
    }

    /// The 3D Skin Layers settings while the mod is on, `None` while it is off
    /// (ADR-0106). Read every frame, so a change in the menu applies at once.
    #[must_use]
    pub fn skin_layers(&self) -> Option<SkinLayerSettings> {
        let view = self
            .registry
            .mods()
            .find(|view| view.meta.id.as_str() == SKIN_LAYERS_ID && view.enabled)?;
        let settings = &view.settings;
        Some(SkinLayerSettings {
            parts: SKIN_LAYER_PARTS
                .iter()
                .filter(|(key, _)| settings.bool(key))
                .fold(0, |parts, (_, bit)| parts | bit),
            first_person_arm: settings.bool("first_person_arm"),
            skulls: settings.bool("skulls"),
            lod_distance: settings.number("lod_distance"),
            head_size: settings.number("head_size"),
            body_size: settings.number("body_size"),
            fast: settings.bool("fast_render"),
        })
    }

    /// The WorldEdit CUI settings while the mod is on (ADR-0107).
    #[must_use]
    pub fn worldedit_cui(&self) -> Option<CuiSettings> {
        let cui = self
            .registry
            .mods()
            .find(|view| view.meta.id.as_str() == WORLDEDIT_CUI_ID && view.enabled)?;
        let color = |key| {
            let hex: &str = cui.settings.text(key);
            u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xff_ffff)
        };
        Some(CuiSettings {
            paint: CuiPaint {
                colors: CUI_COLORS.map(color),
                grid: cui
                    .settings
                    .bool("grid")
                    .then(|| cui.settings.number("grid_spacing")),
            },
            line_width: cui.settings.number("line_width"),
            through_blocks: cui.settings.bool("through_blocks"),
        })
    }

    /// Whether the Fullbright mod is on: the world is lit at full strength.
    #[must_use]
    pub fn fullbright(&self) -> bool {
        self.registry
            .mods()
            .any(|view| view.meta.id.as_str() == FULLBRIGHT_ID && view.enabled)
    }

    /// The registry, for the mods menu to list the mods.
    #[must_use]
    pub fn registry(&self) -> &ModRegistry {
        &self.registry
    }

    /// The registry, for the mods menu to change a setting.
    #[cfg(test)]
    pub fn registry_mut(&mut self) -> &mut ModRegistry {
        &mut self.registry
    }

    /// Starts a session of the mods menu: the history is empty and "cancel"
    /// goes back to the state of now.
    pub fn begin_edit(&mut self) {
        self.history = History::default();
        self.origin = Some(self.registry.config());
    }

    /// Whether there is a change to undo, and one to redo.
    #[must_use]
    pub fn history_state(&self) -> (bool, bool) {
        (self.history.can_undo(), self.history.can_redo())
    }

    /// Applies what the player did on the mods menu, HUD editor included, and
    /// remembers the state before it so it can be undone. Returns whether the
    /// saved state may have changed, so the caller writes it to disk.
    ///
    /// # Errors
    ///
    /// [`RegistryError`] if the change names a mod or a setting that does not
    /// exist.
    pub fn apply_change(&mut self, change: &ModsOutcome) -> Result<bool, RegistryError> {
        let restored = match change {
            ModsOutcome::Hud(HudEditorOutcome::Undo) => self.history.undo(self.registry.config()),
            ModsOutcome::Hud(HudEditorOutcome::Redo) => self.history.redo(self.registry.config()),
            ModsOutcome::Hud(HudEditorOutcome::Cancel) => {
                self.history = History::default();
                self.origin.clone()
            }
            _ => {
                let before = self.registry.config();
                let changed = crate::mods::menu::apply(&mut self.registry, change)?;
                if changed {
                    self.history.record(before, &history_tag(change));
                }
                return Ok(changed);
            }
        };
        let Some(config) = restored else {
            return Ok(false);
        };
        self.registry.apply_config(&config);
        Ok(true)
    }

    /// The state to save in `options.toml`.
    #[must_use]
    pub fn config(&self) -> ModsConfig {
        self.registry.config()
    }

    fn context(&self, frame: &FrameInput) -> ModContext {
        let [x, y, z] = frame.eye;
        ModContext {
            now_ms: frame.now_ms,
            fps: frame.fps,
            frame_ms: frame.frame_ms,
            position: [x, y - EYE_HEIGHT, z],
            yaw: frame.yaw_radians.to_degrees(),
            pitch: frame.pitch_radians.to_degrees(),
            sprinting: frame.sprinting,
            left_clicks: self.left_clicks,
            right_clicks: self.right_clicks,
            ping_ms: frame.ping_ms,
            keys: frame.keys,
            combat: frame.combat,
            armor: frame.armor,
            held: frame.held,
            effects: frame.effects,
        }
    }
}

/// The external mods' view of the built-in context (spec §8.4 item 1, ADR-0086
/// F3.9): the same frame, without the key state, which mods never see.
fn frame_facts(ctx: &ModContext) -> FrameFacts {
    FrameFacts {
        now_ms: ctx.now_ms,
        position: ctx.position,
        fps: ctx.fps,
        frame_ms: ctx.frame_ms,
        yaw: ctx.yaw,
        pitch: ctx.pitch,
        left_clicks: ctx.left_clicks,
        right_clicks: ctx.right_clicks,
        ping_ms: ctx.ping_ms,
        sprinting: ctx.sprinting,
        camera: FrameCamera::default(),
    }
}

/// The camera of a frame as the mods see it in `Frame` (API 1.1): the matrix the
/// renderer draws the world with, relative to the same render origin, on a
/// framebuffer of `viewport` physical pixels.
#[must_use]
pub fn frame_camera(camera: &Camera, (width, height): (u32, u32)) -> FrameCamera {
    let origin = camera.render_origin();
    FrameCamera {
        eye: camera.eye().to_array(),
        render_origin: origin.to_array(),
        view_proj: camera.view_projection_from(origin).to_cols_array_2d(),
        viewport: [width, height],
        gui_scale: gui_scale(width, height) as f32,
        fov_y: camera.effective_fov_degrees(),
        aspect: camera.aspect(),
        view_bob: camera.view_bob().to_cols_array_2d(),
    }
}

/// What a change is about, for the history to merge the frames of one slider
/// drag into one step; empty for a change that is a step of its own.
fn history_tag(change: &ModsOutcome) -> String {
    match change {
        ModsOutcome::Set { id, key, .. } => format!("{id}/{key}"),
        ModsOutcome::Hud(HudEditorOutcome::Scaled { id, .. }) => format!("{id}/scale"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> FrameInput {
        FrameInput {
            eye: [10.0, 65.62, -3.0],
            yaw_radians: std::f32::consts::PI,
            ..FrameInput::default()
        }
    }

    #[test]
    fn the_frame_event_is_the_snapshot_the_builtin_mods_read() {
        use std::sync::{Arc, Mutex};
        use umicraft_core::module::ModuleId;
        let mut runtime = runtime();
        runtime.note_click(true);
        let seen = Arc::new(Mutex::new(None));
        let mut bus = EventBus::default();
        let sink = Arc::clone(&seen);
        bus.on::<Frame, _>(ModuleId::new("test"), 0, move |event, _| {
            *sink.lock().expect("not poisoned") = Some(event.facts());
        });
        let input = frame();
        let ctx = runtime.context(&input);
        runtime.update(&input);
        assert!(
            seen.lock().expect("not poisoned").is_none(),
            "not before the camera"
        );
        let camera = FrameCamera {
            eye: [10.0, 70.0, -3.0],
            gui_scale: 2.0,
            ..FrameCamera::default()
        };
        runtime.dispatch_frame(camera, &mut bus);
        runtime.dispatch_frame(camera, &mut bus);
        let facts = seen
            .lock()
            .expect("not poisoned")
            .expect("the bus saw the frame");
        assert_eq!(facts.position, ctx.position);
        assert_eq!(
            (facts.yaw, facts.pitch, facts.fps),
            (ctx.yaw, ctx.pitch, ctx.fps)
        );
        assert_eq!((facts.left_clicks, facts.ping_ms), (1, ctx.ping_ms));
        assert_eq!(facts.camera, camera);
    }

    #[test]
    fn the_frame_camera_is_the_matrix_the_world_is_drawn_with() {
        let mut camera = Camera::from_minecraft(1_000_000.25, 70.0, -2_000_000.75, 30.0, 10.0);
        camera.set_aspect(1920, 1080);
        camera.set_fov_degrees(70.0);
        camera.set_view_effects(1.1, glam::Mat4::IDENTITY);
        let facts = frame_camera(&camera, (1920, 1080));
        assert_eq!(facts.render_origin, camera.render_origin().to_array());
        assert!((facts.fov_y - 77.0).abs() < 1e-3, "the sprint factor is in");
        assert_eq!(facts.viewport, [1920, 1080]);
        // A point ahead of the eye lands in the middle of the screen.
        let ahead = camera.eye() + camera.forward().as_dvec3() * 10.0;
        let relative = (ahead - camera.render_origin()).as_vec3().extend(1.0);
        let clip = glam::Mat4::from_cols_array_2d(&facts.view_proj) * relative;
        assert!((clip.x / clip.w).abs() < 1e-3 && (clip.y / clip.w).abs() < 1e-3);
    }

    #[test]
    fn the_frame_event_is_sent_once_per_update() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;
        use umicraft_core::module::ModuleId;
        let mut runtime = runtime();
        let count = Arc::new(AtomicU32::new(0));
        let mut bus = EventBus::default();
        let sink = Arc::clone(&count);
        bus.on::<Frame, _>(ModuleId::new("test"), 0, move |_, _| {
            sink.fetch_add(1, Ordering::Relaxed);
        });
        runtime.dispatch_frame(FrameCamera::default(), &mut bus);
        runtime.update(&frame());
        runtime.dispatch_frame(FrameCamera::default(), &mut bus);
        runtime.dispatch_frame(FrameCamera::default(), &mut bus);
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn the_context_is_in_feet_and_degrees() {
        let runtime = ModsRuntime::new(&ModsOptions::default());
        let ctx = runtime.context(&frame());
        assert!((ctx.position[1] - 64.0).abs() < 1e-9);
        assert!((ctx.yaw - 180.0).abs() < 1e-3);
    }

    #[test]
    fn the_facts_of_the_frame_reach_the_mods() {
        let runtime = ModsRuntime::new(&ModsOptions::default());
        let input = FrameInput {
            keys: KeyState {
                forward: true,
                ..KeyState::default()
            },
            combat: CombatInfo { hits: 3, hurts: 1 },
            ..frame()
        };
        let ctx = runtime.context(&input);
        assert!(ctx.keys.forward);
        assert_eq!(ctx.combat, CombatInfo { hits: 3, hurts: 1 });
    }

    #[test]
    fn clicks_are_counted_for_one_frame_only() {
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        runtime.note_click(true);
        runtime.note_click(true);
        runtime.note_click(false);
        let ctx = runtime.context(&frame());
        assert_eq!((ctx.left_clicks, ctx.right_clicks), (2, 1));
        runtime.update(&frame());
        let ctx = runtime.context(&frame());
        assert_eq!((ctx.left_clicks, ctx.right_clicks), (0, 0));
    }

    #[test]
    fn the_saved_state_is_kept_and_given_back() {
        let mut config = ModsOptions::default();
        config.0.insert("future".into(), Default::default());
        let runtime = ModsRuntime::new(&config);
        assert!(runtime.config().0.contains_key("future"));
    }

    #[test]
    fn an_idle_mod_set_leaves_the_input_alone() {
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        let mut state = InputState {
            forward: -1.0,
            sprint: true,
            ..InputState::default()
        };
        let before = state;
        runtime.apply_to_state(&mut state);
        assert_eq!(state, before);
    }

    #[test]
    fn the_motion_blur_is_off_until_the_mod_is_switched_on() {
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        assert_eq!(runtime.motion_blur(), None);
        runtime
            .registry_mut()
            .set_enabled("motion_blur", true)
            .expect("the mod exists");
        assert_eq!(
            runtime.motion_blur(),
            Some(MotionBlurSettings {
                version: MotionBlurVersion::V3,
                strength: 0.5,
            }),
            "the best version at half strength"
        );
        runtime
            .registry_mut()
            .set_enabled("motion_blur", false)
            .expect("the mod exists");
        assert_eq!(runtime.motion_blur(), None);
    }

    #[test]
    fn the_capes_settings_follow_the_switch_the_choice_and_the_toggles() {
        use umicraft_builtin_mods::SettingValue;
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        assert_eq!(
            runtime.capes(),
            Some(CapeSettings {
                own: OwnCape::All,
                enabled: [true; 4],
            }),
            "on by default, every provider on, for the player too"
        );
        let registry = runtime.registry_mut();
        registry
            .set_setting(
                CAPES_ID,
                CAPES_OWN_SOURCE,
                &SettingValue::Text("labymod".into()),
            )
            .expect("the setting exists");
        registry
            .set_setting(CAPES_ID, "cosmetica", &SettingValue::Bool(false))
            .expect("the setting exists");
        assert_eq!(
            runtime.capes(),
            Some(CapeSettings {
                own: OwnCape::Provider(CapeProvider::LabyMod),
                enabled: [true, true, false, true],
            })
        );
        runtime
            .registry_mut()
            .set_enabled(CAPES_ID, false)
            .expect("the mod exists");
        assert_eq!(runtime.capes(), None);
    }

    #[test]
    fn the_skin_layers_follow_the_switch_and_survive_a_restart() {
        use umicraft_builtin_mods::SettingValue;
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        assert_eq!(runtime.skin_layers(), None, "off by default");
        let registry = runtime.registry_mut();
        registry
            .set_enabled(SKIN_LAYERS_ID, true)
            .expect("the mod exists");
        let defaults = SkinLayerSettings {
            parts: 0x7E,
            first_person_arm: true,
            skulls: true,
            lod_distance: 12.0,
            head_size: 1.15,
            body_size: 1.15,
            fast: false,
        };
        let read = runtime.skin_layers().expect("on");
        assert_eq!(read.parts, defaults.parts);
        assert_eq!(read.lod_distance, defaults.lod_distance);
        let registry = runtime.registry_mut();
        let toggles = SKIN_LAYER_PARTS
            .map(|(key, _)| key)
            .into_iter()
            .chain(["first_person_arm", "skulls"]);
        for key in toggles {
            registry
                .set_setting(SKIN_LAYERS_ID, key, &SettingValue::Bool(false))
                .expect("the setting exists");
        }
        for (key, value) in [
            ("lod_distance", 30.0),
            ("head_size", 1.2),
            ("body_size", 1.1),
        ] {
            registry
                .set_setting(SKIN_LAYERS_ID, key, &SettingValue::Number(value))
                .expect("the setting exists");
        }
        registry
            .set_setting(SKIN_LAYERS_ID, "fast_render", &SettingValue::Bool(true))
            .expect("the setting exists");
        let changed = runtime.skin_layers().expect("on");
        assert_eq!(changed.parts, 0);
        assert!(!changed.first_person_arm && !changed.skulls && changed.fast);
        let saved = toml::to_string(&runtime.config()).expect("serializes");
        let restarted = ModsRuntime::new(&toml::from_str(&saved).expect("parses"));
        assert_eq!(restarted.skin_layers(), Some(changed));

        let broken = "[skin_layers_3d]\nenabled = true\n[skin_layers_3d.settings]\n\
                      head = \"maybe\"\nlod_distance = [1]\nhead_size = 99.0\n";
        let repaired = ModsRuntime::new(&toml::from_str(broken).expect("parses"))
            .skin_layers()
            .expect("on");
        assert_eq!(repaired.parts, defaults.parts);
        assert_eq!(repaired.lod_distance, defaults.lod_distance);
        assert_eq!(repaired.head_size, 1.25, "clamped to the slider");
    }

    #[test]
    fn the_legacy_animations_follow_the_switch_and_the_toggles() {
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        assert_eq!(runtime.legacy_animations(), LegacyAnimations::default());
        runtime
            .registry_mut()
            .set_enabled(LEGACY_ANIMATIONS_ID, true)
            .expect("the mod exists");
        runtime
            .registry_mut()
            .set_setting(
                LEGACY_ANIMATIONS_ID,
                "equip",
                &umicraft_builtin_mods::SettingValue::Bool(false),
            )
            .expect("the setting exists");
        assert_eq!(
            runtime.legacy_animations(),
            LegacyAnimations {
                block_hit: true,
                equip: false,
                sneak_camera: true,
                item_position: true,
                third_person: true,
            }
        );
        assert_eq!(runtime.biped_style(), BipedStyle::V1_7);
        runtime
            .registry_mut()
            .set_enabled(LEGACY_ANIMATIONS_ID, false)
            .expect("the mod exists");
        assert_eq!(runtime.biped_style(), BipedStyle::V1_8);
        assert_eq!(runtime.legacy_animations(), LegacyAnimations::default());
    }

    #[test]
    fn the_worldedit_cui_options_survive_a_restart_and_a_bad_table_is_repaired() {
        use umicraft_builtin_mods::SettingValue;
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        assert_eq!(runtime.worldedit_cui(), None, "off by default");
        let registry = runtime.registry_mut();
        registry
            .set_enabled(WORLDEDIT_CUI_ID, true)
            .expect("the mod exists");
        let defaults = runtime.worldedit_cui().expect("on");
        for (key, value) in [
            ("outline_color", SettingValue::Text("#010203".into())),
            ("grid_color", SettingValue::Text("#040506".into())),
            ("first_color", SettingValue::Text("#070809".into())),
            ("second_color", SettingValue::Text("#0a0b0c".into())),
            ("point_color", SettingValue::Text("#0d0e0f".into())),
            ("grid_spacing", SettingValue::Number(4.0)),
            ("through_blocks", SettingValue::Bool(false)),
            ("line_width", SettingValue::Number(3.5)),
        ] {
            runtime
                .registry_mut()
                .set_setting(WORLDEDIT_CUI_ID, key, &value)
                .expect("the setting exists");
        }
        let chosen = CuiSettings {
            paint: CuiPaint {
                colors: [0x010203, 0x040506, 0x070809, 0x0a0b0c, 0x0d0e0f],
                grid: Some(4.0),
            },
            line_width: 3.5,
            through_blocks: false,
        };
        assert_eq!(runtime.worldedit_cui(), Some(chosen));
        runtime
            .registry_mut()
            .set_setting(WORLDEDIT_CUI_ID, "grid", &SettingValue::Bool(false))
            .expect("the setting exists");
        let text = toml::to_string(&runtime.config()).expect("serializes");
        let restarted = ModsRuntime::new(&toml::from_str(&text).expect("parses"));
        assert_eq!(restarted.worldedit_cui().map(|c| c.paint.grid), Some(None));
        assert_eq!(restarted.worldedit_cui().map(|c| c.line_width), Some(3.5));

        let bad: ModsOptions = toml::from_str(
            "[worldedit_cui]\nenabled = true\n[worldedit_cui.settings]\nline_width = \"wide\"\noutline_color = 7\n",
        )
        .expect("parses");
        assert_eq!(ModsRuntime::new(&bad).worldedit_cui(), Some(defaults));
    }

    #[test]
    fn no_hurt_cam_is_off_until_the_mod_is_switched_on() {
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        assert!(!runtime.no_hurt_cam());
        runtime
            .registry_mut()
            .set_enabled("no_hurt_cam", true)
            .expect("the mod exists");
        assert!(runtime.no_hurt_cam());
    }

    #[test]
    fn fullbright_is_off_until_the_mod_is_switched_on() {
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        assert!(!runtime.fullbright());
        runtime
            .registry_mut()
            .set_enabled("fullbright", true)
            .expect("the mod exists");
        assert!(runtime.fullbright());
        runtime
            .registry_mut()
            .set_enabled("fullbright", false)
            .expect("the mod exists");
        assert!(!runtime.fullbright());
    }

    #[test]
    fn the_motion_blur_follows_its_settings() {
        use umicraft_builtin_mods::SettingValue;
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        let registry = runtime.registry_mut();
        registry
            .set_enabled("motion_blur", true)
            .expect("the mod exists");
        for (key, expected) in [
            ("v1", MotionBlurVersion::V1),
            ("v2", MotionBlurVersion::V2),
            ("v3", MotionBlurVersion::V3),
        ] {
            runtime
                .registry_mut()
                .set_setting("motion_blur", "version", &SettingValue::Text(key.into()))
                .expect("the setting exists");
            assert_eq!(runtime.motion_blur().map(|s| s.version), Some(expected));
        }
        runtime
            .registry_mut()
            .set_setting("motion_blur", "strength", &SettingValue::Number(0.8))
            .expect("the setting exists");
        assert_eq!(runtime.motion_blur().map(|s| s.strength), Some(0.8));
    }

    #[test]
    fn a_toggled_sprint_survives_a_restart() {
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        runtime
            .registry_mut()
            .set_enabled("toggle_sprint", true)
            .expect("the mod exists");
        assert!(!runtime.take_state_changed(), "nothing pressed yet");
        let walk = |runtime: &mut ModsRuntime, sprint: bool| {
            let mut state = InputState {
                forward: 1.0,
                sprint,
                ..InputState::default()
            };
            runtime.apply_to_state(&mut state);
            state.sprint
        };
        assert!(walk(&mut runtime, true), "one press switches sprint on");
        assert!(runtime.take_state_changed(), "and it is worth saving");
        assert!(!runtime.take_state_changed(), "once");

        // The options go through a file and a new run reads them back.
        let text = toml::to_string(&runtime.config()).expect("serializes");
        let saved: ModsOptions = toml::from_str(&text).expect("parses");
        let mut restarted = ModsRuntime::new(&saved);
        assert!(
            walk(&mut restarted, false),
            "sprint is still on, with no press"
        );
        assert!(!restarted.take_state_changed(), "loading is not a change");
    }

    /// Regression: the first toggle sprint only worked when the key was pressed
    /// while already walking forward, because standing still reset its state.
    #[test]
    fn toggle_sprint_works_when_the_key_is_pressed_before_walking() {
        let mut runtime = ModsRuntime::new(&ModsOptions::default());
        runtime
            .registry_mut()
            .set_enabled("toggle_sprint", true)
            .expect("the mod exists");
        let mut frame = |forward: f32, sprint: bool| {
            let mut state = InputState {
                forward,
                sprint,
                ..InputState::default()
            };
            runtime.apply_to_state(&mut state);
            state.sprint
        };
        assert!(!frame(0.0, true), "the key is pressed standing still");
        assert!(!frame(0.0, false), "and released");
        assert!(frame(1.0, false), "walking forward now sprints");
        assert!(frame(1.0, false), "and keeps sprinting");
    }

    use umicraft_builtin_mods::{Anchor, HudPlacement};
    use umicraft_ui::menus::{HudPresetKind, ModValue};
    use umicraft_ui::Rect;

    fn runtime() -> ModsRuntime {
        let mut mods = ModsRuntime::new(&crate::options::ModsOptions::default());
        mods.begin_edit();
        mods
    }

    fn place(id: &str, x: f32) -> ModsOutcome {
        ModsOutcome::Hud(HudEditorOutcome::Placed {
            id: id.into(),
            rect: Rect::new(x, 50.0, 40.0, 10.0),
            scale: 1.0,
            screen: [400.0, 300.0],
        })
    }

    fn placement(mods: &ModsRuntime, id: &str) -> Option<HudPlacement> {
        mods.registry()
            .mods()
            .find(|view| view.meta.id.as_str() == id)?
            .placement
    }

    fn hud(outcome: HudEditorOutcome) -> ModsOutcome {
        ModsOutcome::Hud(outcome)
    }

    #[test]
    fn undo_and_redo_walk_the_changes_of_the_menu() {
        let mut mods = runtime();
        let start = placement(&mods, "fps");
        assert_eq!(mods.history_state(), (false, false));
        assert_eq!(mods.apply_change(&place("fps", 100.0)), Ok(true));
        let first = placement(&mods, "fps");
        assert_eq!(mods.apply_change(&place("fps", 200.0)), Ok(true));
        let second = placement(&mods, "fps");
        assert_ne!(first, second);
        assert_eq!(mods.history_state(), (true, false));

        assert_eq!(mods.apply_change(&hud(HudEditorOutcome::Undo)), Ok(true));
        assert_eq!(placement(&mods, "fps"), first);
        assert_eq!(mods.apply_change(&hud(HudEditorOutcome::Undo)), Ok(true));
        assert_eq!(placement(&mods, "fps"), start);
        assert_eq!(mods.apply_change(&hud(HudEditorOutcome::Undo)), Ok(false));
        assert_eq!(mods.history_state(), (false, true));

        assert_eq!(mods.apply_change(&hud(HudEditorOutcome::Redo)), Ok(true));
        assert_eq!(mods.apply_change(&hud(HudEditorOutcome::Redo)), Ok(true));
        assert_eq!(placement(&mods, "fps"), second);
        assert_eq!(mods.apply_change(&hud(HudEditorOutcome::Redo)), Ok(false));
    }

    #[test]
    fn undo_covers_the_switches_the_settings_the_lock_and_the_presets() {
        let mut mods = runtime();
        let before = mods.config();
        let changes = [
            ModsOutcome::Toggle {
                id: "cps".into(),
                enabled: true,
            },
            ModsOutcome::Set {
                id: "fps".into(),
                key: "background".into(),
                value: ModValue::Bool(false),
            },
            hud(HudEditorOutcome::Lock {
                id: "fps".into(),
                locked: true,
            }),
            hud(HudEditorOutcome::Preset(HudPresetKind::Minimal)),
        ];
        for change in &changes {
            assert_eq!(mods.apply_change(change), Ok(true), "{change:?}");
        }
        assert_ne!(mods.config(), before);
        for _ in &changes {
            assert_eq!(mods.apply_change(&hud(HudEditorOutcome::Undo)), Ok(true));
        }
        assert_eq!(mods.config(), before);
    }

    #[test]
    fn the_frames_of_one_slider_drag_are_one_step() {
        let mut mods = runtime();
        let before = mods.config();
        for opacity in [0.4, 0.5, 0.6, 0.7] {
            let change = ModsOutcome::Set {
                id: "fps".into(),
                key: "background_opacity".into(),
                value: ModValue::Number(opacity),
            };
            assert_eq!(mods.apply_change(&change), Ok(true));
        }
        assert_eq!(mods.apply_change(&hud(HudEditorOutcome::Undo)), Ok(true));
        assert_eq!(mods.config(), before, "one undo takes the whole drag back");
    }

    #[test]
    fn cancel_goes_back_to_the_state_the_menu_opened_on() {
        let mut mods = runtime();
        let opened = mods.config();
        for change in [
            place("fps", 120.0),
            hud(HudEditorOutcome::Preset(HudPresetKind::Pvp)),
            hud(HudEditorOutcome::Save),
        ] {
            assert_eq!(mods.apply_change(&change), Ok(true));
        }
        assert_eq!(mods.apply_change(&hud(HudEditorOutcome::Cancel)), Ok(true));
        assert_eq!(mods.config(), opened);
        assert_eq!(mods.history_state(), (false, false));
    }

    #[test]
    fn a_saved_layout_comes_back_after_a_restart_as_the_custom_preset() {
        let mut mods = runtime();
        assert_eq!(mods.apply_change(&place("fps", 300.0)), Ok(true));
        let saved = placement(&mods, "fps");
        assert_eq!(mods.apply_change(&hud(HudEditorOutcome::Save)), Ok(true));

        // Through `options.toml`, as the window saves it after every change.
        let text = toml::to_string(&mods.config()).expect("serializes");
        let mut restarted = ModsRuntime::new(&toml::from_str(&text).expect("parses"));
        assert_eq!(placement(&restarted, "fps"), saved, "the layout is kept");
        restarted.begin_edit();
        let minimal = hud(HudEditorOutcome::Preset(HudPresetKind::Minimal));
        assert_eq!(restarted.apply_change(&minimal), Ok(true));
        assert_ne!(placement(&restarted, "fps"), saved);
        let custom = hud(HudEditorOutcome::Preset(HudPresetKind::Custom));
        assert_eq!(restarted.apply_change(&custom), Ok(true));
        assert_eq!(placement(&restarted, "fps"), saved);
    }

    #[test]
    fn reset_all_and_the_presets_leave_a_locked_widget_where_it_is() {
        let mut mods = runtime();
        assert_eq!(mods.apply_change(&place("fps", 200.0)), Ok(true));
        let here = placement(&mods, "fps");
        assert_eq!(here.map(|p| p.anchor), Some(Anchor::TopCenter));
        let lock = hud(HudEditorOutcome::Lock {
            id: "fps".into(),
            locked: true,
        });
        assert_eq!(mods.apply_change(&lock), Ok(true));
        for change in [
            hud(HudEditorOutcome::ResetAll),
            hud(HudEditorOutcome::Preset(HudPresetKind::Pvp)),
            hud(HudEditorOutcome::Preset(HudPresetKind::Default)),
        ] {
            assert_eq!(mods.apply_change(&change), Ok(true));
            assert_eq!(placement(&mods, "fps"), here, "{change:?}");
        }
    }

    #[test]
    fn a_change_the_registry_refuses_leaves_no_step_to_undo() {
        let mut mods = runtime();
        assert!(mods.apply_change(&place("ghost", 10.0)).is_err());
        assert_eq!(mods.history_state(), (false, false));
    }
}

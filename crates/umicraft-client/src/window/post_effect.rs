// SPDX-License-Identifier: MIT OR Apache-2.0

//! Which post effect the game is drawn through (`EntityRenderer`): the ones
//! "Super Secret Settings" goes through, and those of the mobs a spectator
//! looks out of.
//!
//! The effects are read from the user's jar and packs ([`GameFiles`]); without
//! them the button does nothing.

use umicraft_game::entity::EntityKind;
use umicraft_game::gamemode::GameMode;
use umicraft_game::view::Perspective;
use umicraft_render::{PostEffect, PostError, PostFiles};

use super::App;
use crate::options::Action;
use crate::resources::game_files::GameFiles;
use crate::world_view::WorldView;

/// The effects of the button, in order; after the last one comes none
/// (`EntityRenderer.shaderResourceLocations`).
const SECRET_EFFECTS: [&str; 24] = [
    "notch",
    "fxaa",
    "art",
    "bumpy",
    "blobs2",
    "pencil",
    "color_convolve",
    "deconverge",
    "flip",
    "invert",
    "ntsc",
    "outline",
    "phosphor",
    "scan_pincushion",
    "sobel",
    "bits",
    "desaturate",
    "green",
    "blur",
    "wobble",
    "blobs",
    "antialias",
    "creeper",
    "spider",
];

/// The effect that outlines the players for a spectator.
const OUTLINE_EFFECT: &str = "entity_outline";

impl PostFiles for GameFiles {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        Self::read(self, path).map(std::borrow::Cow::into_owned)
    }

    fn image(&self, path: &str) -> Option<(Vec<u8>, u32, u32)> {
        self.read_png(path)
    }
}

/// Where the game is seen from, which picks the effect of a mob.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Viewpoint {
    perspective: Perspective,
    /// The kind of the entity the view follows, if it is not the player.
    spectated: Option<EntityKind>,
}

/// The effect in use.
#[derive(Debug, Default)]
pub(super) struct PostEffectState {
    /// The effect the button is at, kept when a view change replaces it.
    secret: Option<usize>,
    current: Option<&'static str>,
    viewpoint: Viewpoint,
    /// Whether the players are outlined this frame.
    pub(super) outlines: bool,
    /// Whether the outline effect was asked of the files, found or not.
    outlines_loaded: bool,
}

impl PostEffectState {
    /// Goes to the next effect of the button (`activateNextShader`), which
    /// only a player who looks out of their own eyes can do.
    fn next(&mut self) {
        if self.viewpoint.spectated.is_none() {
            let next = self.secret.map_or(0, |index| index + 1);
            self.secret = (next < SECRET_EFFECTS.len()).then_some(next);
            self.current = self.secret.map(|index| SECRET_EFFECTS[index]);
        }
    }

    /// Follows a change of the view: another entity, the first person or the
    /// view from behind load the effect of what is looked out of, and so end
    /// that of the button; the view from the front changes nothing
    /// (`setRenderViewEntity`, `Minecraft.runTick`).
    fn look_from(&mut self, viewpoint: Viewpoint) {
        let before = std::mem::replace(&mut self.viewpoint, viewpoint);
        let turned = before.perspective != viewpoint.perspective;
        if before.spectated != viewpoint.spectated
            || (turned && viewpoint.perspective == Perspective::FirstPerson)
        {
            self.current = viewpoint.spectated.and_then(mob_effect);
        } else if turned && viewpoint.perspective == Perspective::ThirdPersonBack {
            self.current = None;
        }
    }

    /// The effect to load again after the files changed
    /// (`onResourceManagerReload`).
    fn reload(&mut self) {
        self.current = match self.secret {
            Some(index) => Some(SECRET_EFFECTS[index]),
            None => self.viewpoint.spectated.and_then(mob_effect),
        };
    }

    /// Forgets everything: no world, or an effect that does not load.
    fn clear(&mut self) {
        self.secret = None;
        self.current = None;
    }
}

/// The effect of looking out of a mob (`loadEntityShader`; the cave spider is
/// an `EntitySpider`).
fn mob_effect(kind: EntityKind) -> Option<&'static str> {
    match kind {
        EntityKind::Creeper => Some("creeper"),
        EntityKind::Spider | EntityKind::CaveSpider => Some("spider"),
        EntityKind::Enderman => Some("invert"),
        _ => None,
    }
}

/// Loads the effect `name` and hands it to `install`; `false` when it cannot be
/// used.
fn load(
    files: &GameFiles,
    name: Option<&str>,
    install: impl FnOnce(Option<&PostEffect>) -> Result<(), PostError>,
) -> bool {
    let effect = name.map(|name| PostEffect::load(name, files)).transpose();
    let loaded = effect.and_then(|effect| install(effect.as_ref()));
    if let Err(error) = &loaded {
        tracing::warn!(%error, effect = name, "could not load the post effect");
    }
    loaded.is_ok()
}

impl App {
    /// Follows the view and the end of the session.
    pub(super) fn sync_post_effect(&mut self) {
        let before = self.post_effect.current;
        if self.session.is_none() {
            self.post_effect.clear();
        } else if let Some((perspective, spectated)) = self.world.as_ref().map(WorldView::viewpoint)
        {
            self.post_effect.look_from(Viewpoint {
                perspective,
                spectated,
            });
        }
        if self.post_effect.current != before {
            self.install_post_effect();
        }
        self.sync_outlines();
    }

    /// Whether the players are outlined: a spectator holds the key
    /// (`RenderGlobal.isRenderEntityOutlines`). The first time loads the effect.
    fn sync_outlines(&mut self) {
        let spectator = self
            .world
            .as_ref()
            .is_some_and(|world| world.music_world().1 == GameMode::Spectator);
        let outlines = spectator && self.held_in_game(Action::SpectatorOutlines);
        if outlines && !self.post_effect.outlines_loaded {
            self.post_effect.outlines_loaded = true;
            self.install_outline_effect(Some(OUTLINE_EFFECT));
        }
        self.post_effect.outlines = outlines;
    }

    fn install_outline_effect(&mut self, name: Option<&str>) {
        if let Some(renderer) = self.renderer.as_mut() {
            load(&self.assets.files, name, |effect| {
                renderer.set_outline_effect(effect)
            });
        }
    }

    /// The "Super Secret Settings..." button.
    pub(super) fn next_post_effect(&mut self) {
        if self.session.is_some() {
            self.post_effect.next();
            self.install_post_effect();
        }
    }

    /// Loads the effect again after the resource packs changed.
    pub(super) fn reload_post_effect(&mut self) {
        self.post_effect.reload();
        self.install_post_effect();
        // The next use of the outlines reads the new files.
        self.post_effect.outlines_loaded = false;
        self.install_outline_effect(None);
    }

    fn install_post_effect(&mut self) {
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let name = self.post_effect.current;
        if !load(&self.assets.files, name, |effect| {
            renderer.set_post_effect(effect)
        }) {
            // The renderer dropped the effect before the one that failed.
            self.post_effect.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use umicraft_render::Renderer;

    use super::*;

    fn first_person(spectated: Option<EntityKind>) -> Viewpoint {
        Viewpoint {
            perspective: Perspective::FirstPerson,
            spectated,
        }
    }

    #[test]
    fn the_button_goes_through_every_effect_then_none() {
        let mut state = PostEffectState::default();
        for name in SECRET_EFFECTS {
            state.next();
            assert_eq!(state.current, Some(name));
        }
        state.next();
        assert_eq!(state.current, None);
        state.next();
        assert_eq!(state.current, Some("notch"));
    }

    #[test]
    fn a_spectator_sees_as_the_mob_does() {
        let mut state = PostEffectState::default();
        for (kind, effect) in [
            (EntityKind::Creeper, Some("creeper")),
            (EntityKind::CaveSpider, Some("spider")),
            (EntityKind::Enderman, Some("invert")),
            (EntityKind::Pig, None),
        ] {
            state.look_from(first_person(Some(kind)));
            assert_eq!(state.current, effect, "{kind:?}");
        }
        // The button is for a player who looks out of their own eyes.
        state.next();
        assert_eq!(state.current, None);
    }

    #[test]
    fn changing_the_perspective_ends_the_effect() {
        let mut state = PostEffectState::default();
        state.next();
        let seen_from = |perspective| Viewpoint {
            perspective,
            spectated: None,
        };
        state.look_from(first_person(None));
        assert_eq!(state.current, Some("notch"), "nothing changed");
        state.look_from(seen_from(Perspective::ThirdPersonBack));
        assert_eq!(state.current, None);
        state.next();
        assert_eq!(state.current, Some("fxaa"), "the button goes on");
        state.look_from(seen_from(Perspective::ThirdPersonFront));
        assert_eq!(state.current, Some("fxaa"));
        state.look_from(first_person(None));
        assert_eq!(state.current, None);
        // New files bring back the effect of the button.
        state.reload();
        assert_eq!(state.current, Some("fxaa"));
        state.clear();
        state.reload();
        assert_eq!(state.current, None);
    }

    /// Every effect of the user's own jar loads and builds. Run with
    /// `cargo test -p umicraft-client --lib every_effect_of_the_jar -- --ignored`.
    #[test]
    #[ignore = "needs a GPU adapter and the user's Minecraft jar"]
    fn every_effect_of_the_jar_builds() {
        let mut renderer = Renderer::new_offscreen(64, 64).expect("offscreen renderer");
        let files = GameFiles::jar_only();
        let failed: Vec<_> = SECRET_EFFECTS
            .into_iter()
            .filter(|name| {
                !load(&files, Some(name), |effect| {
                    renderer.set_post_effect(effect)
                })
            })
            .collect();
        assert_eq!(failed, [""; 0]);
        assert!(load(&files, Some(OUTLINE_EFFECT), |effect| {
            renderer.set_outline_effect(effect)
        }));
    }
}

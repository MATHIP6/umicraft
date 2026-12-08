// SPDX-License-Identifier: MIT OR Apache-2.0

//! The game input driven by the key bindings: a key or a mouse button, bound
//! to any action, is held or pressed through the same [`Binding`] path
//! (`Minecraft.runTick` reads `KeyBinding.isKeyDown` / `isPressed` the same
//! way for keys and mouse buttons).

use std::path::PathBuf;

use umicraft_core::lang::Lang;
use umicraft_render::RenderError;
use winit::event::{ElementState, MouseButton};
use winit::keyboard::KeyCode;

use super::App;
use crate::game::GameEvent;
use crate::options::{Action, Binding};
use crate::screenshot::file;

impl App {
    /// Whether the binding of `action` is held. Shift and Control are told
    /// apart: only the key that is bound counts, so the left Shift sneaks and
    /// the right one is free (it opens the mods menu). Alt still counts
    /// through its twin.
    pub(super) fn held(&self, action: Action) -> bool {
        match self.options.keys.get(action) {
            Binding::Key(key) => {
                self.input.keys.contains(&key)
                    || modifier_twin(key).is_some_and(|twin| self.input.keys.contains(&twin))
            }
            Binding::Mouse(index) => self.input.buttons.contains(&index),
            Binding::Unbound => false,
        }
    }

    /// Notes that `button` went up, whatever screen is open.
    ///
    /// `Minecraft.runTick` updates the state of every key binding on each
    /// event before the screen sees it, so a button pressed in the game and
    /// released over a container the server opened (the lobby compass) is not
    /// left held for the game that comes next.
    pub(super) fn release_button(&mut self, button: MouseButton) {
        if let Some(Binding::Mouse(index)) = Binding::from_mouse(button) {
            self.input.buttons.remove(&index);
        }
    }

    /// Lets go of every held key and button and drops the clicks that wait
    /// (`KeyBinding.unPressAllKeys`, which `Minecraft.setIngameNotInFocus`
    /// calls when a screen takes the mouse).
    pub(super) fn unpress_all(&mut self) {
        self.input.keys.clear();
        self.input.buttons.clear();
        self.presses.attack_presses = 0;
        self.presses.use_presses = 0;
        self.presses.pick_block = false;
        self.presses.hotbar_keys = [0; 9];
    }

    /// Runs the actions bound to a key or button that was just pressed, then
    /// tells the mods whose key binding it is.
    pub(super) fn press_binding(&mut self, binding: Binding) {
        let actions: Vec<Action> = self.options.keys.actions_for(binding).collect();
        for action in actions {
            // An action that opened a screen takes the press; the others wait.
            if self.screen != crate::screens::Screen::None {
                break;
            }
            self.run_action(action);
        }
        // The keys of the mods fire too, unless an action opened a screen first:
        // a mod binding on the chat key must not act behind the open chat.
        if self.screen() == crate::screens::Screen::None {
            self.emit_key_pressed(binding);
        }
    }

    fn run_action(&mut self, action: Action) {
        match action {
            Action::Chat => self.open_chat(""),
            Action::Command => self.open_chat("/"),
            Action::Inventory => self.open_inventory(),
            // One press more each time (`KeyBinding.onTick`): two clicks
            // within one tick are two clicks, not one.
            Action::Attack if self.input.mouse_captured => {
                self.presses.attack_presses = self.presses.attack_presses.saturating_add(1);
            }
            Action::Use if self.input.mouse_captured => {
                self.presses.use_presses = self.presses.use_presses.saturating_add(1);
            }
            Action::PickBlock => self.presses.pick_block |= self.input.mouse_captured,
            Action::Drop if self.input.mouse_captured => {
                self.presses.drop_item = Some(self.drop_kind())
            }
            Action::TogglePerspective => self.presses.toggle_perspective = true,
            Action::ToggleSelection if self.mods.worldedit_cui().is_some() => {
                self.hide_selection = !self.hide_selection;
            }
            Action::ClearSelection => {
                self.send_event(GameEvent::ClearSelection);
            }
            Action::Screenshot => self.presses.screenshot = true,
            Action::Fullscreen => self.options.video.fullscreen = !self.options.video.fullscreen,
            other => {
                if let Some(slot) = other.hotbar_slot() {
                    // One press more for that key (`KeyBinding.onTick`); the
                    // game picks the slot, as `runTick` does.
                    let presses = &mut self.presses.hotbar_keys[usize::from(slot)];
                    *presses = presses.saturating_add(1);
                }
            }
        }
    }

    /// Writes a captured frame to the `screenshots` folder on a background
    /// worker thread so PNG encoding and disk I/O never stall the render loop,
    /// then reports the outcome in the log and in the in-game chat.
    pub(super) fn save_screenshot(&self, captured: Result<umicraft_render::Image, RenderError>) {
        let folder = umicraft_assets::cache::data_dir().map(|dir| dir.join(file::FOLDER));
        let lang = std::sync::Arc::clone(&self.lang);
        let events = self
            .session
            .as_ref()
            .map(|session| session.events().clone());
        let spawned = std::thread::Builder::new()
            .name("umicraft-screenshot".to_string())
            .spawn(move || {
                let saved = match (captured, folder) {
                    (Ok(image), Some(folder)) => {
                        file::save(&folder, &image.rgba, image.width, image.height)
                            .map_err(|error| error.to_string())
                    }
                    (Err(error), _) => Err(error.to_string()),
                    (_, None) => Err("no data folder".to_string()),
                };
                match &saved {
                    Ok(path) => tracing::info!(path = %path.display(), "saved screenshot"),
                    Err(error) => tracing::warn!(%error, "could not save the screenshot"),
                }
                // `Minecraft.runTick` prints the result in the chat. Without a game
                // there is no chat to print in: the log above is all there is.
                if let Some(events) = events {
                    let _ =
                        events.try_send(GameEvent::LocalChat(screenshot_chat_line(&lang, &saved)));
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not spawn screenshot worker");
        }
    }

    /// Tells the built-in mods about a left or right click (for a CPS counter).
    fn count_click(&mut self, button: MouseButton) {
        match button {
            MouseButton::Left => self.mods.note_click(true),
            MouseButton::Right => self.mods.note_click(false),
            _ => {}
        }
    }

    /// Handles a mouse button while the game owns the mouse. A click with the
    /// mouse free grabs it (as `Minecraft.runTick` does) and does nothing
    /// else; otherwise the button is tracked and its actions run.
    pub(super) fn handle_game_mouse(&mut self, state: ElementState, button: MouseButton) {
        let Some(Binding::Mouse(index)) = Binding::from_mouse(button) else {
            return;
        };
        match state {
            ElementState::Pressed if !self.input.mouse_captured => self.capture_mouse(true),
            ElementState::Pressed => {
                self.input.buttons.insert(index);
                self.count_click(button);
                self.press_binding(Binding::Mouse(index));
                self.input.last_time = std::time::Instant::now();
                self.publish_input();
            }
            ElementState::Released => {
                self.input.buttons.remove(&index);
                self.input.last_time = std::time::Instant::now();
                self.publish_input();
            }
        }
    }
}

/// The chat line that tells how the screenshot went: the name of the file
/// (`ScreenShotHelper`: `screenshot.success`), or the reason it failed
/// (`screenshot.failure`).
fn screenshot_chat_line(lang: &Lang, saved: &Result<PathBuf, String>) -> String {
    match saved {
        Ok(path) => {
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            lang.tr_args("umicraft.screenshot.saved", &[&name])
        }
        Err(error) => lang.tr_args("umicraft.screenshot.failed", &[error]),
    }
}

/// The key on the other side of the keyboard that counts as the same
/// modifier: holding either Alt triggers the binding. Shift and Control have
/// no twin: the left and the right key are two different keys.
fn modifier_twin(key: KeyCode) -> Option<KeyCode> {
    match key {
        KeyCode::AltLeft => Some(KeyCode::AltRight),
        KeyCode::AltRight => Some(KeyCode::AltLeft),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lang() -> Lang {
        Lang::builtin().with_client_layer(
            Some("umicraft.screenshot.saved=Saved screenshot as %s\numicraft.screenshot.failed=Failed: %s\n"),
            None,
        )
    }

    #[test]
    fn the_chat_names_the_file_that_was_saved() {
        let saved = Ok(PathBuf::from("C:/data/screenshots/2026-11-08_06.47.56.png"));
        assert_eq!(
            screenshot_chat_line(&lang(), &saved),
            "Saved screenshot as 2026-11-08_06.47.56.png"
        );
    }

    #[test]
    fn the_chat_gives_the_reason_when_the_screenshot_failed() {
        let failed = Err("no data folder".to_string());
        assert_eq!(
            screenshot_chat_line(&lang(), &failed),
            "Failed: no data folder"
        );
    }

    #[test]
    fn alt_is_held_through_its_twin() {
        assert_eq!(modifier_twin(KeyCode::AltLeft), Some(KeyCode::AltRight));
        assert_eq!(modifier_twin(KeyCode::AltRight), Some(KeyCode::AltLeft));
        assert_eq!(modifier_twin(KeyCode::KeyW), None);
    }

    #[test]
    fn the_left_and_right_shift_and_control_are_different_keys() {
        for key in [
            KeyCode::ShiftLeft,
            KeyCode::ShiftRight,
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
        ] {
            assert_eq!(modifier_twin(key), None, "{key:?}");
        }
    }
}

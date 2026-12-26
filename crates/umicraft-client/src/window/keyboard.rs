// SPDX-License-Identifier: MIT OR Apache-2.0

//! The keys: bindings to actions, the menu keys and the debug toggles.

use std::time::Instant;

use umicraft_game::item_use::DropKind;
use winit::event::{ElementState, KeyEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};

use super::debug_chords::DebugChord;
use super::App;
use crate::input::ui::shortcut_code;
use crate::input::PickKind;
use crate::options::{Action, Binding};
use crate::screens::Screen;

impl App {
    /// The key of `event` as a text field reads it: with Control held, the
    /// shortcut letters follow the layout (Control+A on an AZERTY keyboard is
    /// not the key at the QWERTY `A`). Gameplay keys keep their position.
    pub(super) fn text_key_code(&self, event: &KeyEvent) -> Option<KeyCode> {
        let PhysicalKey::Code(code) = event.physical_key else {
            return None;
        };
        Some(if self.input.ctrl_held {
            shortcut_code(event, code)
        } else {
            code
        })
    }

    pub(super) fn handle_key(&mut self, event_loop: &ActiveEventLoop, event: KeyEvent) {
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        // A key that goes up is released for the game whatever screen is open
        // (`Minecraft.runTick` sets the key binding state before the screen).
        if event.state == ElementState::Released {
            self.input.keys.remove(&code);
        }
        // The screenshot key works on every screen, the options aside (a key
        // being rebound there must reach the page): in the reference tick it
        // sits outside the key handling of the screens.
        if event.state == ElementState::Pressed
            && !event.repeat
            && self.screen() != Screen::Options
            && matches!(self.options.keys.get(Action::Screenshot), Binding::Key(key) if key == code)
        {
            self.presses.screenshot = true;
            return;
        }
        if self.take_mods_shortcut(&event, code) {
            return;
        }
        match self.screen() {
            Screen::PackPrompt => {
                self.ui_input.key(code, event.state, event.text.as_deref());
                return;
            }
            Screen::Chat => {
                self.handle_chat_key(event);
                return;
            }
            _ if self.death_screen_visible() => {
                // MCP GuiGameOver.keyTyped does nothing: Escape does not close it.
                return;
            }
            Screen::Creative => {
                self.handle_creative_key(&event);
                return;
            }
            Screen::Inventory => {
                self.handle_inventory_key(event_loop, event);
                return;
            }
            Screen::Sign | Screen::Book => {
                self.handle_text_screen_key(&event);
                return;
            }
            Screen::GameMenu => {
                self.handle_menu_key(event);
                return;
            }
            Screen::Options => {
                self.handle_options_key(event);
                return;
            }
            Screen::Mods => {
                self.handle_mods_key(&event);
                return;
            }
            Screen::Title
            | Screen::Loading
            | Screen::ServerList
            | Screen::ServerEdit
            | Screen::ConfirmDelete
            | Screen::Accounts
            | Screen::Connecting
            | Screen::Disconnected
            | Screen::Credits
            | Screen::Stats
            | Screen::Achievements => {
                self.handle_menu_screen_key(&event);
                return;
            }
            Screen::None => {}
        }
        match event.state {
            ElementState::Pressed => {
                if !event.repeat {
                    match code {
                        KeyCode::Escape => {
                            self.set_screen(Screen::None.after_escape(self.options_menu.origin))
                        }
                        KeyCode::F1 => self.show_overlay = !self.show_overlay,
                        // The text screen toggles when F3 comes back up, and
                        // only if no chord used it (see `debug_chords`).
                        KeyCode::F3 => self.f3_chord_used = false,
                        // F3 + a letter is a chord, whatever that letter is
                        // bound to.
                        _ => match DebugChord::from_key(code).filter(|_| self.f3_held()) {
                            Some(chord) => self.run_debug_chord(chord),
                            None => self.press_binding(Binding::Key(code)),
                        },
                    }
                }
                self.input.keys.insert(code);
                self.input.last_time = Instant::now();
                self.publish_input();
            }
            ElementState::Released => {
                if code == KeyCode::F3 && !self.f3_chord_used {
                    self.toggle_f3_screen();
                }
                self.input.keys.remove(&code);
                self.input.last_time = Instant::now();
                self.publish_input();
            }
        }
    }

    /// What the drop key drops: the whole stack with Ctrl held
    /// (MCP Minecraft.runTick line 2084, GuiScreen.isCtrlKeyDown).
    pub(super) fn drop_kind(&self) -> DropKind {
        if self.ctrl_down() {
            DropKind::Stack
        } else {
            DropKind::One
        }
    }

    /// What the pick block button copies: the block entity too with Ctrl held
    /// (MCP `Minecraft.middleClickMouse`).
    pub(super) fn pick_kind(&self) -> PickKind {
        if self.ctrl_down() {
            PickKind::WithBlockEntity
        } else {
            PickKind::Item
        }
    }

    /// MCP `GuiScreen.isCtrlKeyDown`.
    fn ctrl_down(&self) -> bool {
        [KeyCode::ControlLeft, KeyCode::ControlRight]
            .iter()
            .any(|key| self.input.keys.contains(key))
    }

    /// Handles a key press while the game menu is open.
    fn handle_menu_key(&mut self, event: KeyEvent) {
        let Some(code) = self.text_key_code(&event) else {
            return;
        };
        if code == KeyCode::Escape {
            if event.state == ElementState::Pressed && !event.repeat {
                self.set_screen(Screen::GameMenu.after_escape(self.options_menu.origin));
            }
            return;
        }
        self.ui_input.key(code, event.state, event.text.as_deref());
    }
}

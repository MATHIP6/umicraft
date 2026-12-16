// SPDX-License-Identifier: MIT OR Apache-2.0

//! Window glue of the menu screens (ADR-0044): the keys they take, the
//! commands `MenuFlow` returns and the pause menu's entries.
//!
//! The screens are drawn by `build_ui_frame`, which owns the borrows of the
//! UI frame; what the player chose is applied here, after the frame.

use std::time::Duration;

use umicraft_core::lang::Lang;
use umicraft_modhost::ScreenSlot;
use umicraft_ui::game_menu::GameMenuAction;
use umicraft_ui::menus::{draw_toast, TitleStyle, Toast};
use umicraft_ui::{FontAtlas, Ui};
use winit::event::KeyEvent;
use winit::event_loop::ActiveEventLoop;

use super::startup::upload_gui_atlas;
use super::App;
use crate::game::GameEvent;
use crate::resources::item_icons::ItemView;
use crate::screens::achievements::{toast_content, AchievementsContext};
use crate::screens::menu_flow::{shown_title_style, MenuCommand};
use crate::screens::options::Page;
use crate::screens::Screen;
use crate::world_view::WorldView;

impl App {
    /// Hands a key to the UI of a menu screen; the screens read Escape and
    /// Enter themselves.
    pub(super) fn handle_menu_screen_key(&mut self, event: &KeyEvent) {
        if let Some(code) = self.text_key_code(event) {
            self.ui_input.key(code, event.state, event.text.as_deref());
        }
    }

    /// Advances the title animation and the double-click timer.
    /// The title screen to draw: the one the options select, or the
    /// classic one while no brand font is bound.
    pub(super) fn title_style(&self) -> TitleStyle {
        shown_title_style(self.options.menu.style(), self.assets.brand_atlas.is_some())
    }

    pub(super) fn advance_menus(&mut self, elapsed: Duration) {
        if self.screen.uses_ui() {
            // The opening animation of the title screen waits for the focus
            // (a fullscreen window that loses it goes to the taskbar anyway).
            // With no window (a headless run) there is nothing to wait for.
            let focused = self.window.as_ref().is_none_or(|window| window.has_focus());
            self.menu.set_window_focused(focused);
            self.menu.advance(elapsed);
        }
    }

    /// Applies the command a menu screen produced in the last UI frame.
    pub(super) fn apply_menu_command(
        &mut self,
        command: MenuCommand,
        event_loop: &ActiveEventLoop,
    ) {
        match command {
            // Joining needs an account: with none saved (and no launcher
            // session), the chooser opens first and says there is none.
            MenuCommand::Connect(_)
                if self.args.session.is_none() && self.menu.identity().is_unchosen() =>
            {
                self.set_screen(Screen::Accounts);
            }
            MenuCommand::Connect(address) => {
                self.remember_last_server();
                self.connect(&address);
            }
            MenuCommand::OpenOptions { page } => self.open_options(page),
            MenuCommand::Quit => {
                self.save_options();
                event_loop.exit();
            }
            // Leaving the connecting screen for the list cancels the attempt.
            MenuCommand::GoTo(Screen::ServerList) if self.screen == Screen::Connecting => {
                self.disconnect();
            }
            MenuCommand::Mods(change) => self.apply_mods_change(&change),
            MenuCommand::GoTo(screen) => self.set_screen(screen),
        }
    }

    /// Applies the entry the player clicked in the pause menu.
    pub(super) fn apply_game_menu_action(&mut self, action: GameMenuAction) {
        // A button a mod took (API 1.8) goes to that mod, not to the vanilla screen.
        let slot = match action {
            GameMenuAction::Achievements => Some(ScreenSlot::MenuAchievements),
            GameMenuAction::Stats => Some(ScreenSlot::MenuStats),
            _ => None,
        };
        let taken = slot.and_then(|slot| self.mod_world.looks.screen.button(slot).cloned());
        if let Some(button) = taken {
            self.press_screen_button(&button);
            return;
        }
        match action {
            GameMenuAction::Resume => {
                self.set_screen(Screen::None);
                self.capture_mouse(true);
            }
            GameMenuAction::Options => self.open_options(Page::Main),
            GameMenuAction::Achievements => {
                self.send_event(GameEvent::RequestStats);
                if let Some(world) = self.world.as_mut() {
                    world.expect_stats();
                }
                self.set_screen(Screen::Achievements);
            }
            GameMenuAction::Stats => {
                self.send_event(GameEvent::RequestStats);
                if let Some(world) = self.world.as_mut() {
                    world.expect_stats();
                }
                self.set_screen(Screen::Stats);
            }
            GameMenuAction::Quit => self.disconnect(),
        }
    }

    /// Grows the GUI atlas with the favicons of the server list and uploads it
    /// when they changed since the last frame, then points the rows at their
    /// regions. Other screens leave the atlas alone.
    pub(super) fn sync_server_icons(&mut self) {
        if self.screen != Screen::ServerList {
            return;
        }
        self.menu.poll();
        let revision = self.menu.icons_revision();
        if revision == self.server_icons_revision {
            return;
        }
        let (Some(atlas), Some(renderer)) =
            (self.assets.gui_atlas.as_ref(), self.renderer.as_mut())
        else {
            return;
        };
        let grown = crate::resources::official::grow_atlas(Some(atlas), &self.menu.icon_images());
        upload_gui_atlas(renderer, Some(&grown));
        self.menu.assign_icon_sheets(&grown);
        self.assets.gui_atlas = Some(grown);
        self.server_icons_revision = revision;
    }

    /// Saves the address of a direct connection as the option that fills the
    /// direct-connect field next time.
    fn remember_last_server(&mut self) {
        let last = self.menu.last_server();
        if self.options.multiplayer.last_server != last {
            self.options.multiplayer.last_server = last.to_string();
            self.save_options();
        }
    }
}

/// Draws the "Achievement get!" plaque over the current screen while the
/// toast of the last unlocked achievement lasts (`GuiAchievement`).
pub(super) fn draw_achievement_toast(
    ui: &mut Ui,
    atlas: &FontAtlas,
    world: Option<&WorldView>,
    (lang, items): (&Lang, ItemView<'_>),
) {
    let Some((id, since)) = world.and_then(WorldView::toast) else {
        return;
    };
    let context = AchievementsContext {
        lang,
        items,
        inventory_key: "",
    };
    let Some((name, icon)) = toast_content(id, context) else {
        return;
    };
    let toast = Toast {
        title: lang.tr("achievement.get"),
        name: &name,
        icon,
        elapsed: since.elapsed(),
    };
    let art = ui.menu_art().achievements;
    draw_toast(ui, atlas, &toast, art.as_ref());
}

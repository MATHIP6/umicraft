// SPDX-License-Identifier: MIT OR Apache-2.0

//! Opening and closing the credits.

use std::time::Instant;

use umicraft_ui::FontAtlas;

use super::App;
use crate::game::GameEvent;
use crate::screens::credits::Credits;
use crate::screens::Screen;

impl App {
    /// Opens the credits when the game thread asks for them (MCP
    /// `handleChangeGameState`, reason 4: a `GuiWinGame`).
    pub(super) fn open_credits(&mut self, atlas: &FontAtlas) {
        let Some(player) = self
            .world
            .as_mut()
            .and_then(|world| world.take_credits_request())
        else {
            return;
        };
        self.credits = Some(Credits::open(
            &self.assets.files,
            atlas,
            &player,
            Instant::now(),
        ));
        self.set_screen(Screen::Credits);
    }

    /// Once the roll is over, asks the server to put the player back in the
    /// overworld and returns to the game. With a full inbox the screen stays
    /// and the next frame tries again: without the request the player would
    /// stay out of the world.
    pub(super) fn close_finished_credits(&mut self) {
        let over = self.credits.as_ref().is_some_and(Credits::is_over);
        if over && self.send_event(GameEvent::Respawn) {
            self.credits = None;
            self.set_screen(Screen::None);
        }
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0

//! The end poem and credits on the window's side: the texts, the clock and
//! whether the roll is over. The drawing is
//! [`umicraft_ui::menus::CreditsRoll`].
//!
//! The texts are Mojang assets read at runtime from the user's own files and
//! never stored (spec §3). Without them only the logo passes.

use std::time::Instant;

use umicraft_ui::menus::CreditsRoll;
use umicraft_ui::{FontAtlas, Ui};

use crate::game::TICK;
use crate::resources::game_files::GameFiles;

/// The files of the poem and of the credits.
const POEM_PATH: &str = "assets/minecraft/texts/end.txt";
const CREDITS_PATH: &str = "assets/minecraft/texts/credits.txt";

/// The credits being shown.
#[derive(Debug)]
pub(crate) struct Credits {
    opened: Instant,
    roll: CreditsRoll,
    over: bool,
}

impl Credits {
    /// Opens the roll at `now` for the player named `player`, wrapped for
    /// `font`. The packs may replace the texts.
    pub(crate) fn open(files: &GameFiles, font: &FontAtlas, player: &str, now: Instant) -> Self {
        let text = |path| {
            files
                .read(path)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default()
        };
        Self {
            opened: now,
            roll: CreditsRoll::new(font, &text(POEM_PATH), &text(CREDITS_PATH), player),
            over: false,
        }
    }

    /// Draws the roll as it is at `now`.
    pub(crate) fn show(&mut self, ui: &mut Ui, atlas: &FontAtlas, now: Instant) {
        let ticks = now.duration_since(self.opened).as_secs_f32() / TICK.as_secs_f32();
        self.over |= self.roll.show(ui, atlas, ticks);
    }

    /// Whether the roll reached its end or the player left it.
    pub(crate) fn is_over(&self) -> bool {
        self.over
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use umicraft_ui::{Rect, UiInput};

    #[test]
    fn without_the_files_the_roll_still_ends() {
        let font = FontAtlas::fallback();
        let start = Instant::now();
        let mut credits = Credits::open(&GameFiles::default(), &font, "Steve", start);
        let viewport = Rect::new(0.0, 0.0, 854.0, 480.0);
        let mut ui = Ui::new(viewport);
        let mut over_after = |seconds| {
            ui.begin_frame(viewport, UiInput::default());
            credits.show(&mut ui, &font, start + Duration::from_secs(seconds));
            let _ = ui.end_frame();
            credits.is_over()
        };
        assert!(!over_after(1));
        assert!(over_after(600));
    }
}

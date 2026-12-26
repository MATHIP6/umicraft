// SPDX-License-Identifier: MIT OR Apache-2.0

//! The end poem and the credits (MCP `GuiWinGame`), shown when the player
//! leaves the End through its portal.
//!
//! The texts are Mojang assets (`texts/end.txt` and `texts/credits.txt`): the
//! caller reads them from the user's own files and passes them in (spec §3).
//! They scroll up under the logo over a slowly moving dirt background. The
//! caller also passes the time since the screen opened, so the roll keeps no
//! clock.
//!
//! Left out: the vignette over the edges, which needs a blend mode the UI pass
//! has not, and the vertical mirroring of the dirt tiles.

use umicraft_core::java_random::JavaRandom;

use super::common::{escape_pressed, Gui, WHITE};
use super::draw_dirt;
use crate::context::Ui;
use crate::legacy_text::{parse_legacy, wrap_legacy};
use crate::styled_text::draw_styled;
use crate::text::FontAtlas;

/// The width of the text column in GUI units (`int i = 274`).
const COLUMN: f32 = 274.0;
/// The height of a line.
const LINE: f32 = 12.0;
/// GUI units scrolled per tick.
const SPEED: f32 = 0.5;
/// The start of the logo below the screen, and of the text below the logo's.
const LOGO_OFFSET: f32 = 50.0;
const TEXT_OFFSET: f32 = 200.0;
/// The blank lines between the poem and the credits.
const GAP_LINES: usize = 8;
/// The edge of a dirt tile (`f2 = 1 / 64`).
const TILE: f32 = 64.0;
/// The mark `end.txt` puts where unreadable text goes: white, obfuscated,
/// green and aqua codes in a row.
const SCRAMBLE_MARK: &str = "\u{a7}f\u{a7}k\u{a7}a\u{a7}b";
/// The seed of the lengths of the unreadable texts.
const SCRAMBLE_SEED: u64 = 8_124_371;
/// The prefix of a centred line.
const CENTERED: &str = "[C]";

/// The wrapped lines of the roll.
///
/// ```
/// use umicraft_ui::menus::CreditsRoll;
/// use umicraft_ui::FontAtlas;
///
/// let roll = CreditsRoll::new(&FontAtlas::fallback(), "Hello PLAYERNAME", "", "Steve");
/// assert!(roll.duration(240.0) > 0.0);
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CreditsRoll {
    lines: Vec<String>,
}

impl CreditsRoll {
    /// Wraps the `poem` (`end.txt`) and the `credits` (`credits.txt`) for
    /// `font`, with `player` in place of `PLAYERNAME`. Either text may be
    /// empty, for a client without the official files.
    #[must_use]
    pub fn new(font: &FontAtlas, poem: &str, credits: &str, player: &str) -> Self {
        let mut lines = Vec::new();
        let mut lengths = JavaRandom::new(SCRAMBLE_SEED);
        for line in poem.lines() {
            let line = scrambled(&line.replace("PLAYERNAME", player), &mut lengths);
            push_paragraph(&mut lines, font, &line);
        }
        lines.extend(std::iter::repeat_n(String::new(), GAP_LINES));
        for line in credits.lines() {
            let line = line.replace("PLAYERNAME", player).replace('\t', "    ");
            push_paragraph(&mut lines, font, &line);
        }
        Self { lines }
    }

    /// The ticks the whole roll takes on a screen `height` GUI units high.
    #[must_use]
    pub fn duration(&self, height: f32) -> f32 {
        (self.lines.len() as f32 * LINE + height * 2.0 + 24.0) / SPEED
    }

    /// Draws the roll `ticks` after it opened. Returns whether it is over:
    /// everything scrolled past, or Escape was pressed.
    pub fn show(&self, ui: &mut Ui, atlas: &FontAtlas, ticks: f32) -> bool {
        let gui = Gui::new(ui.viewport());
        let duration = self.duration(gui.height);
        draw_background(ui, &gui, ticks, duration);

        let logo = gui.height + LOGO_OFFSET - ticks * SPEED;
        gui.logo(ui, atlas, logo);
        self.draw_lines(ui, atlas, &gui, ticks, logo + TEXT_OFFSET);
        ticks > duration || escape_pressed(ui)
    }

    /// Draws the lines on the screen, the first one at GUI `top`.
    fn draw_lines(&self, ui: &mut Ui, atlas: &FontAtlas, gui: &Gui, ticks: f32, top: f32) {
        let left = (gui.width / 2.0).floor() - COLUMN / 2.0;
        for (index, line) in self.lines.iter().enumerate() {
            let y = top + index as f32 * LINE;
            if y >= gui.height {
                break;
            }
            if y + LINE + 8.0 <= 0.0 || line.is_empty() {
                continue;
            }
            let (text, x) = match line.strip_prefix(CENTERED) {
                Some(text) => (text, left + (COLUMN - atlas.measure(text, 1.0)) / 2.0),
                None => (line.as_str(), left),
            };
            let at = gui.rect(x, y, 0.0, 0.0);
            // The unreadable glyphs change every four ticks, each line on its
            // own (`fontRandom.setSeed`).
            let tick = (ticks / 4.0) as u32 ^ (index as u32).wrapping_mul(0x9E37_79B9);
            let runs = parse_legacy(text, WHITE);
            draw_styled(ui.draw(), atlas, [at.x, at.y], &runs, gui.scale, true, tick);
        }
    }
}

/// Wraps `text` into `lines`, with a blank line after it.
fn push_paragraph(lines: &mut Vec<String>, font: &FontAtlas, text: &str) {
    lines.extend(wrap_legacy(font, text, COLUMN));
    lines.push(String::new());
}

/// Puts 3 to 6 unreadable glyphs in place of each mark of `line`.
fn scrambled(line: &str, lengths: &mut JavaRandom) -> String {
    let mut parts = line.split(SCRAMBLE_MARK);
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let length = lengths.next_int(4) as usize + 3;
        text.push_str("\u{a7}f\u{a7}k");
        text.extend(std::iter::repeat_n('X', length));
        text.push_str(part);
    }
    text
}

/// The dirt behind the text: it scrolls at half the speed of the text, fades
/// in at the start and out at the end (`drawWinGameScreen`).
fn draw_background(ui: &mut Ui, gui: &Gui, ticks: f32, duration: f32) {
    let fade = (ticks * 0.02)
        .min((duration - 20.0 - ticks) * 0.005)
        .clamp(0.0, 1.0);
    let shade = fade * fade * 96.0 / 255.0;
    let viewport = ui.viewport();
    let lift = ticks * 0.5 * SPEED * gui.scale;
    draw_dirt(
        ui,
        viewport,
        [viewport.x, viewport.bottom() - lift],
        TILE * gui.scale,
        [shade, shade, shade, 1.0],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::DrawCommand;
    use crate::input::{Key, UiInput};
    use crate::menus::common::testing::{frame, key, VIEWPORT};

    fn roll(poem: &str, credits: &str) -> CreditsRoll {
        CreditsRoll::new(&FontAtlas::fallback(), poem, credits, "Steve")
    }

    fn texts(roll: &CreditsRoll, ticks: f32) -> Vec<(f32, String)> {
        frame(UiInput::default(), |ui| {
            roll.show(ui, &FontAtlas::fallback(), ticks);
            ui.draw()
                .commands()
                .iter()
                .filter_map(|command| match command {
                    DrawCommand::Text { position, text, .. } => {
                        Some((position[1], text.to_string()))
                    }
                    _ => None,
                })
                .collect()
        })
    }

    #[test]
    fn the_player_is_named_and_the_two_texts_are_apart() {
        let roll = roll("Hi PLAYERNAME", "\tby PLAYERNAME");
        assert_eq!(roll.lines.first().map(String::as_str), Some("Hi Steve"));
        assert_eq!(roll.lines[2 + GAP_LINES], "    by Steve");
        assert_eq!(roll.lines.len(), 4 + GAP_LINES);
    }

    #[test]
    fn a_mark_becomes_a_short_unreadable_text() {
        let mut lengths = JavaRandom::new(SCRAMBLE_SEED);
        let line = format!("a{SCRAMBLE_MARK}b{SCRAMBLE_MARK}");
        for _ in 0..50 {
            let text = scrambled(&line, &mut lengths);
            assert!(!text.contains(SCRAMBLE_MARK));
            let glyphs = text.matches('X').count();
            assert!((6..=12).contains(&glyphs), "{text}");
        }
    }

    #[test]
    fn the_text_rises_by_half_a_unit_per_tick() {
        let roll = roll("A line", "");
        let y = |ticks| {
            texts(&roll, ticks)
                .into_iter()
                .find(|(_, text)| text == "A line")
                .map(|(y, _)| y)
        };
        assert_eq!(y(0.0), None, "it starts below the screen");
        let (first, later) = (y(600.0).expect("visible"), y(610.0).expect("visible"));
        let scale = Gui::new(VIEWPORT).scale;
        assert!((first - later - 5.0 * scale).abs() < 1e-3);
    }

    #[test]
    fn the_roll_ends_by_itself_or_with_escape() {
        let roll = roll("A line", "Credits");
        let over = |input, ticks| frame(input, |ui| roll.show(ui, &FontAtlas::fallback(), ticks));
        let end = roll.duration(Gui::new(VIEWPORT).height);
        assert!(!over(UiInput::default(), end - 1.0));
        assert!(over(UiInput::default(), end + 1.0));
        assert!(over(key(Key::Escape), 0.0));
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0

//! Helpers shared by the overlay drawers: styled runs from views, their
//! width, the obfuscation tick and the line wrapping of the tab list header.
//!
//! Wrapping follows MCP `FontRenderer.listFormattedStringToWidth`: it breaks
//! at the last space that fits, at an explicit newline, or inside a word that
//! is wider than the line.

use umicraft_ui::styled_text::{self, draw_styled, styled_width, StyledRun};
use umicraft_ui::{DrawList, FontAtlas};

use crate::hud::{ChatRunView, HudState};

/// The runs as styled runs with `alpha`, optionally all italic
/// (`EnumChatFormatting.ITALIC + text`).
pub(super) fn styled(runs: &[ChatRunView], alpha: f32, italic: bool) -> Vec<StyledRun> {
    let channel = |value: u8| f32::from(value) / 255.0;
    runs.iter()
        .map(|run| StyledRun {
            text: run.text.clone(),
            color: [
                channel(run.color[0]),
                channel(run.color[1]),
                channel(run.color[2]),
                alpha,
            ],
            bold: run.bold,
            italic: run.italic || italic,
            underlined: run.underlined,
            strikethrough: run.strikethrough,
            obfuscated: run.obfuscated,
            bold_width: run.bold_width,
        })
        .collect()
}

/// The width of the runs in GUI units (`FontRenderer.getStringWidth`).
pub(super) fn width(font: &FontAtlas, runs: &[ChatRunView]) -> f32 {
    styled_width(font, &styled(runs, 1.0, false), 1.0)
}

/// Draws `runs` at `at` (in pixels) with `alpha` and the shadow of
/// `drawStringWithShadow` (or none for `drawString`).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_runs(
    list: &mut DrawList,
    font: &FontAtlas,
    state: &HudState,
    at: [f32; 2],
    runs: &[ChatRunView],
    scale: f32,
    alpha: f32,
    shadow: bool,
) -> f32 {
    draw_styled(
        list,
        font,
        at,
        &styled(runs, alpha, false),
        scale,
        shadow,
        obfuscation_tick(state),
    )
}

/// The tick of the obfuscated glyphs at the clock of `state`; a HUD without a
/// clock is frozen.
pub(super) fn obfuscation_tick(state: &HudState) -> u32 {
    state.now.map_or(0, styled_text::obfuscation_tick)
}

/// Splits `runs` into rows no wider than `max_width`.
pub(super) fn wrap(
    font: &FontAtlas,
    runs: &[ChatRunView],
    max_width: f32,
) -> Vec<Vec<ChatRunView>> {
    let glyphs: Vec<(char, usize)> = runs
        .iter()
        .enumerate()
        .flat_map(|(index, run)| run.text.chars().map(move |c| (c, index)))
        .collect();
    let advance = |(character, index): (char, usize)| {
        font.advance(character, 1.0) + if runs[index].bold { 1.0 } else { 0.0 }
    };

    let mut rows = Vec::new();
    let mut start = 0;
    while start < glyphs.len() {
        let mut end = start;
        let mut row_width = 0.0;
        let mut newline = false;
        while end < glyphs.len() {
            if glyphs[end].0 == '\n' {
                newline = true;
                break;
            }
            let next = row_width + advance(glyphs[end]);
            if next > max_width && end > start {
                break;
            }
            row_width = next;
            end += 1;
        }
        let (row_end, next_start) = if newline || end == glyphs.len() {
            (end, end + usize::from(newline))
        } else {
            match (start..=end).rev().find(|&i| glyphs[i].0 == ' ') {
                Some(space) => (space, space + 1),
                None => (end, end),
            }
        };
        rows.push(regroup(runs, &glyphs[start..row_end]));
        start = next_start;
    }
    rows
}

/// Glyphs back into runs that keep the style of the run they came from.
fn regroup(runs: &[ChatRunView], glyphs: &[(char, usize)]) -> Vec<ChatRunView> {
    let mut out: Vec<(usize, ChatRunView)> = Vec::new();
    for &(character, index) in glyphs {
        match out.last_mut() {
            Some((last, run)) if *last == index => run.text.push(character),
            _ => out.push((
                index,
                ChatRunView {
                    text: character.to_string(),
                    ..runs[index].clone()
                },
            )),
        }
    }
    // A row starts with the codes in force (`getFormatFromString`), which no
    // longer tell of a bold that a colour ended in an earlier row.
    let mut bold_seen = false;
    out.into_iter()
        .map(|(_, mut run)| {
            bold_seen |= run.bold;
            run.bold_width &= bold_seen;
            run
        })
        .collect()
}

/// A run of plain white text, for tests.
#[cfg(test)]
pub(super) fn run(text: &str) -> ChatRunView {
    ChatRunView {
        text: text.to_owned(),
        color: [255; 3],
        bold: false,
        italic: false,
        underlined: false,
        strikethrough: false,
        obfuscated: false,
        ..ChatRunView::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::plain_text;

    fn rows(text: &str, max: f32) -> Vec<String> {
        let font = FontAtlas::fallback();
        wrap(&font, &[run(text)], max)
            .iter()
            .map(|row| plain_text(row))
            .collect()
    }

    /// Regression: the tick was the age of the clock of the frame, always 0,
    /// so obfuscated text never moved.
    #[test]
    fn the_obfuscation_tick_follows_the_clock_of_the_state() {
        // The ticks count from the first clock any test of the process gave:
        // fix it, then measure well after it.
        let now = std::time::Instant::now();
        let _epoch = styled_text::obfuscation_tick(now);
        let start = now + std::time::Duration::from_secs(3600);
        let tick = |ms| {
            obfuscation_tick(&HudState {
                now: Some(start + std::time::Duration::from_millis(ms)),
                ..HudState::default()
            })
        };
        assert_eq!(tick(150), tick(0) + 3);
    }

    #[test]
    fn a_short_line_stays_in_one_row() {
        assert_eq!(rows("hello", 500.0), ["hello"]);
    }

    #[test]
    fn a_newline_starts_a_row() {
        assert_eq!(rows("a\nb", 500.0), ["a", "b"]);
        assert_eq!(rows("a\n", 500.0), ["a"]);
    }

    #[test]
    fn a_long_line_breaks_at_a_space_that_fits() {
        let font = FontAtlas::fallback();
        let one = font.measure("aaaa", 1.0);
        let wrapped = rows("aaaa bbbb", one + 1.0);
        assert_eq!(wrapped, ["aaaa", "bbbb"]);
    }

    #[test]
    fn a_word_wider_than_the_row_breaks_inside() {
        let font = FontAtlas::fallback();
        let two = font.measure("aa", 1.0);
        let wrapped = rows("aaaaa", two);
        assert!(
            wrapped.len() >= 2 && wrapped.concat() == "aaaaa",
            "{wrapped:?}"
        );
    }

    #[test]
    fn the_measured_bold_ends_with_the_row_of_the_bold_text() {
        let font = FontAtlas::fallback();
        let mut bold = run("a ");
        bold.bold = true;
        let mut after = run("b\nc");
        after.bold_width = true;
        let wrapped = wrap(&font, &[bold, after], 500.0);
        assert!(wrapped[0][1].bold_width);
        assert!(!wrapped[1][0].bold_width);
    }

    #[test]
    fn rows_keep_the_style_of_their_runs() {
        let font = FontAtlas::fallback();
        let mut red = run("red ");
        red.color = [255, 0, 0];
        let wrapped = wrap(&font, &[red, run("white")], 500.0);
        assert_eq!(wrapped.len(), 1);
        assert_eq!(wrapped[0].len(), 2);
        assert_eq!(wrapped[0][0].color, [255, 0, 0]);
    }
}

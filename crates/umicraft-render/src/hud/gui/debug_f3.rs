// SPDX-License-Identifier: MIT OR Apache-2.0

//! Drawing of the vanilla F3 screen (P9-g).
//!
//! Mirrors MCP 1.8.8 `GuiOverlayDebug.renderDebugInfoLeft` and
//! `renderDebugInfoRight`: each non-empty line gets a `0x90505050` band
//! (`drawRect(x - 1, y - 1, x + width + 1, y + 8, -1873784752)`) behind text
//! of colour `0xE0E0E0` drawn without shadow (`drawString(s, x, y, 14737632)`).
//! Lines are 9 units apart starting at `y = 2`; the left column starts at
//! `x = 2`, the right one ends at `width - 2`. Empty lines draw nothing but
//! keep their row.
//!
//! Better F3 (ADR-0105) draws the same rows with a [`DebugF3Style`]: its own
//! colours, band, shadow, size and slide.

use umicraft_game::debug_f3::LineStyle;
use umicraft_ui::{Color, DrawList, FontAtlas, Rect, TextStyle};

use crate::hud::{DebugF3Style, DebugF3View, LagometerView};

/// `FontRenderer.FONT_HEIGHT`, the row pitch of both columns.
const LINE_HEIGHT: f32 = 9.0;
/// The band colour `-1873784752` = `0x90505050` (ARGB).
const BAND: Color = [80.0 / 255.0, 80.0 / 255.0, 80.0 / 255.0, 144.0 / 255.0];
/// The text colour `14737632` = `0xE0E0E0`.
const INK: Color = [224.0 / 255.0, 224.0 / 255.0, 224.0 / 255.0, 1.0];
/// `EnumChatFormatting.GREEN` (`0x55FF55`).
const GREEN: Color = [85.0 / 255.0, 1.0, 85.0 / 255.0, 1.0];
/// `EnumChatFormatting.RED` (`0xFF5555`).
const RED: Color = [1.0, 85.0 / 255.0, 85.0 / 255.0, 1.0];

/// Draws both columns of the F3 screen in GUI units scaled by `sf`.
pub(super) fn draw_debug_f3(
    list: &mut DrawList,
    view: &DebugF3View,
    gw: f32,
    sf: f32,
    font: &FontAtlas,
) {
    let style = view.style.as_ref();
    let scale = style.map_or(1.0, |style| style.scale);
    let (sf, gw) = (sf * scale, gw / scale);
    // How much of its width a line still has to travel, plus its margin.
    let out = style.map_or(0.0, |style| 1.0 - style.slide);
    let away = move |width: f32| out * (width + 3.0);
    for (row, line) in view.left.iter().enumerate() {
        let ink = Ink::of(style, |style| style.left.get(row));
        draw_line(list, font, (line, ink), row, sf, |width| 2.0 - away(width));
    }
    for (row, line) in view.right.iter().enumerate() {
        let ink = Ink::of(style, |style| style.right.get(row));
        draw_line(list, font, (line, ink), row, sf, |width| {
            gw - 2.0 - width + away(width)
        });
    }
}

/// How one row is painted.
#[derive(Debug, Clone, Copy)]
struct Ink {
    band: Option<Color>,
    shadow: bool,
    label_len: usize,
    label: Color,
    value: Color,
}

impl Ink {
    /// The vanilla look.
    const VANILLA: Self = Self {
        band: Some(BAND),
        shadow: false,
        label_len: 0,
        label: INK,
        value: INK,
    };

    fn of<'a>(
        style: Option<&'a DebugF3Style>,
        line: impl Fn(&'a DebugF3Style) -> Option<&'a LineStyle>,
    ) -> Self {
        let Some(style) = style else {
            return Self::VANILLA;
        };
        let base = Self {
            band: style.band,
            shadow: style.shadow,
            ..Self::VANILLA
        };
        line(style).map_or(base, |line| Self {
            label_len: line.label_len,
            label: rgb(line.label),
            value: rgb(line.value),
            ..base
        })
    }
}

/// `0xRRGGBB` as an opaque colour.
fn rgb(color: u32) -> Color {
    let channel = |shift: u32| ((color >> shift) & 0xff) as f32 / 255.0;
    [channel(16), channel(8), channel(0), 1.0]
}

/// Draws the one-line Show FPS readout where the F3 screen starts.
pub(super) fn draw_fps_line(list: &mut DrawList, line: &str, sf: f32, font: &FontAtlas) {
    draw_line(list, font, (line, Ink::VANILLA), 0, sf, |_| 2.0);
}

/// Height of the Lagometer graph in GUI units.
const GRAPH_HEIGHT: f32 = 60.0;
/// Microseconds that fill the graph: 33.3 ms, two 60 Hz frames.
const GRAPH_FULL_US: f32 = 33_333.0;
/// Frame bars of a frame within 60 Hz.
const FRAME_OK: Color = [85.0 / 255.0, 1.0, 85.0 / 255.0, 0.8];
/// Frame bars that missed 60 Hz.
const FRAME_SLOW: Color = [1.0, 85.0 / 255.0, 85.0 / 255.0, 0.8];
/// The sync share of a frame.
const SYNC: Color = [1.0, 1.0, 85.0 / 255.0, 0.9];
/// The mesh upload share of the sync.
const UPLOAD: Color = [85.0 / 255.0, 85.0 / 255.0, 1.0, 0.9];
/// Microseconds of a 60 Hz frame.
const FRAME_60_US: u32 = 16_667;

/// Draws the Lagometer graph in the bottom-left corner: one column per
/// sample, newest on the right, as tall as the timer (full height 33 ms).
/// Each column shows the frame, with the sync and the upload drawn over it.
pub(super) fn draw_lagometer(
    list: &mut DrawList,
    view: &LagometerView,
    gh: f32,
    sf: f32,
    max_columns: usize,
) {
    let columns = view.frame.len().min(max_columns);
    if columns == 0 {
        return;
    }
    let base = gh - 2.0;
    list.rect(
        Rect::new(
            sf,
            (base - GRAPH_HEIGHT - 1.0) * sf,
            (columns as f32 + 2.0) * sf,
            (GRAPH_HEIGHT + 2.0) * sf,
        ),
        BAND,
    );
    let first = view.frame.len() - columns;
    for (column, &frame) in view.frame[first..].iter().enumerate() {
        let x = (2 + column) as f32 * sf;
        let colour = if frame > FRAME_60_US {
            FRAME_SLOW
        } else {
            FRAME_OK
        };
        bar(list, x, base, sf, frame, colour);
        let at = first + column;
        for (timer, colour) in [(&view.sync, SYNC), (&view.upload, UPLOAD)] {
            if let Some(&us) = timer.get(at) {
                bar(list, x, base, sf, us, colour);
            }
        }
    }
}

/// One column of `us` microseconds standing on `base` (GUI units).
fn bar(list: &mut DrawList, x: f32, base: f32, sf: f32, us: u32, colour: Color) {
    let height = (us as f32 / GRAPH_FULL_US).min(1.0) * GRAPH_HEIGHT;
    if height > 0.0 {
        list.rect(Rect::new(x, (base - height) * sf, sf, height * sf), colour);
    }
}

/// Splits a line at the `\u{a7}a` / `\u{a7}c` prefixes into coloured pieces.
///
/// The F3 screen only ever uses green and red (boolean properties); any other
/// code is dropped with its sign, like an unknown code in `FontRenderer`.
fn colour_runs(line: &str, ink: Color) -> Vec<(String, Color)> {
    let mut runs = Vec::new();
    let mut color = ink;
    let mut current = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\u{a7}' {
            current.push(c);
            continue;
        }
        if !current.is_empty() {
            runs.push((std::mem::take(&mut current), color));
        }
        color = match chars.next() {
            Some('a') => GREEN,
            Some('c') => RED,
            _ => ink,
        };
    }
    if !current.is_empty() {
        runs.push((current, color));
    }
    runs
}

/// Draws one row: the band behind it, then its coloured runs.
fn draw_line(
    list: &mut DrawList,
    font: &FontAtlas,
    (line, ink): (&str, Ink),
    row: usize,
    sf: f32,
    left_of: impl Fn(f32) -> f32,
) {
    let runs = match line.split_at_checked(ink.label_len) {
        Some((label, value)) if !label.is_empty() => {
            let mut runs = colour_runs(label, ink.label);
            runs.extend(colour_runs(value, ink.value));
            runs
        }
        _ => colour_runs(line, ink.value),
    };
    if runs.is_empty() {
        return;
    }
    let width: f32 = runs.iter().map(|(text, _)| font.measure(text, 1.0)).sum();
    let x = left_of(width);
    let y = 2.0 + LINE_HEIGHT * row as f32;
    if let Some(band) = ink.band {
        list.rect(
            Rect::new(
                (x - 1.0) * sf,
                (y - 1.0) * sf,
                (width + 2.0) * sf,
                LINE_HEIGHT * sf,
            ),
            band,
        );
    }
    let mut pen = x;
    for (text, color) in &runs {
        if ink.shadow {
            // `FontRenderer`'s shadow: a quarter of the colour, one unit off.
            let [r, g, b, a] = *color;
            let dark = [r * 0.25, g * 0.25, b * 0.25, a];
            let at = [(pen + 1.0) * sf, (y + 1.0) * sf];
            list.text(at, text, TextStyle::new(sf, dark));
        }
        list.text([pen * sf, y * sf], text, TextStyle::new(sf, *color));
        pen += font.measure(text, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use umicraft_ui::DrawCommand;

    use super::*;

    fn rects(list: &DrawList) -> Vec<Rect> {
        list.commands()
            .iter()
            .filter_map(|command| match command {
                DrawCommand::Rect { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn runs_split_on_colour_codes_and_ignore_the_codes_in_width() {
        let runs = colour_runs("powered: \u{a7}atrue", INK);
        assert_eq!(
            runs,
            vec![("powered: ".to_owned(), INK), ("true".to_owned(), GREEN)]
        );
        assert!(colour_runs("", INK).is_empty());
        assert_eq!(colour_runs("x: \u{a7}cfalse", INK)[1].1, RED);
    }

    #[test]
    fn the_lagometer_draws_one_column_per_sample_up_to_the_width() {
        let mut list = DrawList::new();
        let view = LagometerView {
            frame: vec![5_000; 10],
            sync: vec![0; 10],
            upload: vec![0; 10],
        };
        draw_lagometer(&mut list, &view, 200.0, 1.0, 4);
        // The backdrop plus four frame bars; zero timers draw nothing.
        assert_eq!(rects(&list).len(), 5);
    }

    #[test]
    fn a_slow_frame_is_red_and_the_bar_stops_at_the_graph_top() {
        let mut list = DrawList::new();
        let view = LagometerView {
            frame: vec![1_000_000],
            ..LagometerView::default()
        };
        draw_lagometer(&mut list, &view, 200.0, 1.0, 8);
        let bars = rects(&list);
        assert_eq!(bars[1].height, GRAPH_HEIGHT);
        let colours: Vec<Color> = list
            .commands()
            .iter()
            .filter_map(|c| match c {
                DrawCommand::Rect { color, .. } => Some(*color),
                _ => None,
            })
            .collect();
        assert_eq!(colours[1], FRAME_SLOW);
    }

    #[test]
    fn an_empty_lagometer_draws_nothing() {
        let mut list = DrawList::new();
        draw_lagometer(&mut list, &LagometerView::default(), 200.0, 1.0, 8);
        assert!(rects(&list).is_empty());
    }

    #[test]
    fn the_fps_line_sits_on_the_first_row() {
        let font = FontAtlas::fallback();
        let mut list = DrawList::new();
        draw_fps_line(&mut list, "60 fps", 1.0, &font);
        assert_eq!(rects(&list)[0].y, 1.0);
    }

    #[test]
    fn better_f3_colours_the_label_scales_and_slides_out() {
        let font = FontAtlas::fallback();
        let line = LineStyle {
            label_len: 4,
            label: 0xff_0000,
            value: 0x00_ff00,
        };
        let mut view = DebugF3View {
            left: vec!["XYZ: 1".into()],
            right: Vec::new(),
            style: Some(DebugF3Style {
                left: vec![line],
                right: Vec::new(),
                shadow: true,
                band: None,
                scale: 2.0,
                slide: 1.0,
            }),
        };
        let texts = |view: &DebugF3View| {
            let mut list = DrawList::new();
            draw_debug_f3(&mut list, view, 400.0, 1.0, &font);
            assert!(rects(&list).is_empty(), "no band");
            list.commands()
                .iter()
                .filter_map(|c| match c {
                    DrawCommand::Text {
                        position, style, ..
                    } => Some((position[0], style.color, style.scale)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let drawn = texts(&view);
        // Shadow and text for the label and for the value.
        assert_eq!(drawn.len(), 4);
        assert_eq!(drawn[1], (4.0, [1.0, 0.0, 0.0, 1.0], 2.0));
        assert_eq!(drawn[3].1, [0.0, 1.0, 0.0, 1.0]);
        view.style.as_mut().expect("styled").slide = 0.0;
        assert!(texts(&view)[1].0 < -font.measure("XYZ: 1", 2.0));
    }

    #[test]
    fn empty_rows_keep_their_height_but_draw_no_band() {
        let font = FontAtlas::fallback();
        let mut list = DrawList::new();
        let view = DebugF3View {
            left: vec!["a".into(), String::new(), "b".into()],
            right: Vec::new(),
            style: None,
        };
        draw_debug_f3(&mut list, &view, 400.0, 1.0, &font);
        let bands = rects(&list);
        assert_eq!(bands.len(), 2);
        // Row 0: band from y - 1 = 1, 9 tall, starting at x - 1 = 1.
        assert_eq!((bands[0].x, bands[0].y, bands[0].height), (1.0, 1.0, 9.0));
        // Row 2 starts 18 units lower.
        assert_eq!(bands[1].y, 19.0);
    }

    #[test]
    fn the_right_column_ends_two_units_from_the_edge_and_scales() {
        let font = FontAtlas::fallback();
        let mut list = DrawList::new();
        let view = DebugF3View {
            left: Vec::new(),
            right: vec!["abc".into()],
            style: None,
        };
        draw_debug_f3(&mut list, &view, 200.0, 2.0, &font);
        let band = rects(&list)[0];
        let width = font.measure("abc", 1.0);
        // The band ends at x + width + 1 = gw - 1, i.e. (gw - 1) * sf.
        assert!((band.x + band.width - 199.0 * 2.0).abs() < 1e-3);
        assert!((band.width - (width + 2.0) * 2.0).abs() < 1e-3);
    }
}

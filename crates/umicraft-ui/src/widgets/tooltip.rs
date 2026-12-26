// SPDX-License-Identifier: MIT OR Apache-2.0

//! The hover tooltip box (MCP `GuiScreen.drawHoveringText`).
//!
//! [`tooltip`] draws already-resolved text rows in the vanilla box: a
//! `0xF0100010` background, a purple border that fades from `0x505000FF` to
//! `0x5028007F`, three GUI pixels of padding, a two pixel gap after the
//! title row and a box placed 12 GUI pixels right of and above the pointer
//! (flipped left, or pushed up, at the screen edges). The widget knows no
//! item types: the caller turns a stack into rows of text and colour. A row
//! may carry legacy `§` codes, which colour and style it like vanilla.
//!
//! [`scrolled_tooltip`] draws the same box from styled runs, moved by a
//! [`TooltipScroll`]: a box that vanilla would cut at a screen edge is brought
//! back inside, or scrolls when it is larger than the screen.

use std::time::Instant;

use crate::draw::{Color, DrawList};
use crate::geom::Rect;
use crate::legacy_text::parse_legacy;
use crate::styled_text::{draw_styled, obfuscation_tick, styled_width, StyledRun};
use crate::text::FontAtlas;
use crate::Ui;

/// Gap between the pointer and the tooltip, in GUI pixels.
const POINTER_OFFSET: f32 = 12.0;
/// Extra shift to the left when the box would leave the right edge, in GUI pixels.
const FLIP_OFFSET: f32 = 28.0;
/// Space between the text and the border, in GUI pixels.
const PADDING: f32 = 3.0;
/// Height of one text row, in GUI pixels.
const LINE_HEIGHT: f32 = 10.0;
/// Height of the glyphs, in GUI pixels.
const GLYPH_HEIGHT: f32 = 8.0;
/// Extra gap after the title row, in GUI pixels.
const TITLE_GAP: f32 = 2.0;
/// The padding and the rim of the box, kept on screen before the text.
const FRAME: f32 = PADDING + 1.0;
/// Space kept after the text at the right and bottom edges; the bottom one is
/// where vanilla pushes the box up.
const END_MARGIN: [f32; 2] = [FRAME, 6.0];
const BACKGROUND: Color = [0.0625, 0.0, 0.0625, 0.94];
const BORDER_TOP: Color = [0.3125, 0.0, 1.0, 0.31];
const BORDER_BOTTOM: Color = [0.157, 0.0, 0.498, 0.31];

/// One row of a tooltip: resolved text and its `0xRRGGBB` colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TooltipRow {
    /// The text to draw.
    pub text: String,
    /// The text colour as `0xRRGGBB`; the shadow is derived from it.
    pub rgb: u32,
}

/// The vanilla position of a tooltip box: right of and above the pointer,
/// flipped to the left of it when it would leave the screen and pushed up
/// when it would leave the bottom. All values in physical pixels.
fn tooltip_origin(pointer: [f32; 2], size: [f32; 2], viewport: Rect, scale: f32) -> [f32; 2] {
    let mut x = pointer[0] + POINTER_OFFSET * scale;
    if x + size[0] > viewport.x + viewport.width {
        x -= (FLIP_OFFSET * scale) + size[0];
    }
    let mut y = pointer[1] - POINTER_OFFSET * scale;
    let bottom = viewport.y + viewport.height;
    if y + size[1] + END_MARGIN[1] * scale > bottom {
        y = bottom - size[1] - END_MARGIN[1] * scale;
    }
    [x, y]
}

/// The text colour as straight RGBA.
fn rgba(rgb: u32, factor: f32) -> Color {
    let channel = |shift: u32| ((rgb >> shift) & 0xFF) as f32 / 255.0 * factor;
    [channel(16), channel(8), channel(0), 1.0]
}

/// A vanilla text colour (`0xRRGGBB`) as the UI pass wants it.
pub fn text_color(rgb: u32) -> Color {
    rgba(rgb, 1.0)
}

/// Draws `rows` in a vanilla tooltip box next to `pointer`.
///
/// `scale` is the GUI scale factor and `viewport` bounds the box (all in
/// physical pixels). The first row is the title: it is followed by an extra
/// gap. Does nothing for an empty slice.
pub fn tooltip(
    ui: &mut Ui,
    atlas: &FontAtlas,
    viewport: Rect,
    scale: f32,
    pointer: [f32; 2],
    rows: &[TooltipRow],
) {
    let runs: Vec<Vec<StyledRun>> = rows
        .iter()
        .map(|row| parse_legacy(&row.text, rgba(row.rgb, 1.0)))
        .collect();
    draw_rows(ui, atlas, viewport, scale, &runs, TITLE_GAP, |size| {
        tooltip_origin(pointer, size, viewport, scale)
    });
}

/// How far a tooltip that does not fit the screen is scrolled.
///
/// The caller keeps one per tooltip and calls [`Self::reset`] when another one
/// is shown, or none.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TooltipScroll {
    /// The offset on each axis, in GUI pixels: `0` shows the left and the top.
    offset: [f32; 2],
    /// The largest offset on each axis, `0` where the last drawn box fits.
    range: [f32; 2],
}

impl TooltipScroll {
    /// Goes back to the top left corner, with nothing to scroll until the next
    /// tooltip is drawn.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Scrolls by `lines` text rows, positive down (or right when
    /// `horizontal`), and stops at the ends of the text.
    ///
    /// Returns whether the wheel was taken: `false` when the last drawn
    /// tooltip fits the screen on that axis, so it can scroll something else.
    pub fn wheel(&mut self, lines: f32, horizontal: bool) -> bool {
        let axis = usize::from(!horizontal);
        if self.range[axis] <= 0.0 {
            return false;
        }
        self.offset[axis] = (self.offset[axis] + lines * LINE_HEIGHT).clamp(0.0, self.range[axis]);
        true
    }

    /// Where the box goes, from its vanilla `origin`. Physical pixels.
    ///
    /// The box stays where vanilla puts it unless an edge would cut it. The
    /// ranges are measured here, for [`Self::wheel`].
    fn place(&mut self, origin: [f32; 2], size: [f32; 2], viewport: Rect, scale: f32) -> [f32; 2] {
        let start = [viewport.x, viewport.y];
        let extent = [viewport.width, viewport.height];
        std::array::from_fn(|axis| {
            let first = start[axis] + FRAME * scale;
            let last = start[axis] + extent[axis] - size[axis] - END_MARGIN[axis] * scale;
            self.range[axis] = ((first - last) / scale).max(0.0);
            self.offset[axis] = self.offset[axis].min(self.range[axis]);
            if self.range[axis] > 0.0 {
                // Whole pixels keep the glyphs sharp.
                first - (self.offset[axis] * scale).round()
            } else {
                origin[axis].clamp(first, last)
            }
        })
    }
}

/// Draws rows of styled runs in the vanilla box next to `pointer`, scrolled by
/// `scroll`.
///
/// The parameters are those of [`tooltip`], except that the runs are drawn as
/// they are (a `§` is a character) and that `title` says whether the first
/// row is a title, with its extra gap. Does nothing for an empty slice.
#[allow(clippy::too_many_arguments)]
pub fn scrolled_tooltip(
    ui: &mut Ui,
    atlas: &FontAtlas,
    viewport: Rect,
    scale: f32,
    pointer: [f32; 2],
    rows: &[Vec<StyledRun>],
    title: bool,
    scroll: &mut TooltipScroll,
) {
    let gap = if title { TITLE_GAP } else { 0.0 };
    draw_rows(ui, atlas, viewport, scale, rows, gap, |size| {
        let origin = tooltip_origin(pointer, size, viewport, scale);
        scroll.place(origin, size, viewport, scale)
    });
}

/// Draws the box and its rows where `place` puts a text block of that size.
fn draw_rows(
    ui: &mut Ui,
    atlas: &FontAtlas,
    viewport: Rect,
    scale: f32,
    rows: &[Vec<StyledRun>],
    title_gap: f32,
    place: impl FnOnce([f32; 2]) -> [f32; 2],
) {
    if rows.is_empty() {
        return;
    }
    let width = rows
        .iter()
        .map(|row| styled_width(atlas, row, scale))
        .fold(0.0, f32::max);
    let size = [width, tooltip_height(rows.len(), title_gap) * scale];
    let [x, y] = place(size);
    draw_box(ui, [x, y], size, scale);

    let tick = obfuscation_tick(Instant::now());
    let visible = viewport.y - LINE_HEIGHT * scale..viewport.y + viewport.height;
    let mut row_y = y;
    for (index, row) in rows.iter().enumerate() {
        // A long NBT view has hundreds of rows, most of them off the screen.
        if visible.contains(&row_y) {
            draw_styled(ui.draw(), atlas, [x, row_y], row, scale, true, tick);
        }
        row_y += if index == 0 {
            LINE_HEIGHT + title_gap
        } else {
            LINE_HEIGHT
        } * scale;
    }
}

/// The height of the text block in GUI pixels (`drawHoveringText`: 8 for one
/// row, `8 + 2 + 10 * (rows - 1)` for more, where 2 is the `title_gap`).
fn tooltip_height(rows: usize, title_gap: f32) -> f32 {
    if rows > 1 {
        GLYPH_HEIGHT + title_gap + (rows - 1) as f32 * LINE_HEIGHT
    } else {
        GLYPH_HEIGHT
    }
}

/// Draws a vertical gradient as one strip per GUI pixel row.
///
/// The colours are interpolated as vanilla does, on the stored channels.
fn gradient_column(
    draw: &mut DrawList,
    origin: [f32; 2],
    size: [f32; 2],
    top: Color,
    bottom: Color,
) {
    let rows = (size[1] / size[0]).round().max(1.0) as u32;
    let strip = size[1] / rows as f32;
    for row in 0..rows {
        let t = (row as f32 + 0.5) / rows as f32;
        let color = std::array::from_fn(|i| top[i] + (bottom[i] - top[i]) * t);
        draw.rect(
            Rect::new(origin[0], origin[1] + strip * row as f32, size[0], strip),
            color,
        );
    }
}

/// The dark background with the purple border around a text block.
fn draw_box(ui: &mut Ui, origin: [f32; 2], size: [f32; 2], scale: f32) {
    let pad = PADDING * scale;
    let (x, y, w, h) = (origin[0], origin[1], size[0], size[1]);
    let (background, border_top, border_bottom) = (BACKGROUND, BORDER_TOP, BORDER_BOTTOM);
    let draw = ui.draw();
    // Background: the body plus a one-pixel rim on every side.
    draw.rect(
        Rect::new(
            x - pad - scale,
            y - pad,
            w + 2.0 * pad + 2.0 * scale,
            h + 2.0 * pad,
        ),
        background,
    );
    draw.rect(
        Rect::new(
            x - pad,
            y - pad - scale,
            w + 2.0 * pad,
            h + 2.0 * pad + 2.0 * scale,
        ),
        background,
    );
    // Border, inside the body: the sides fade from the top colour to the
    // bottom one (`GuiScreen.drawHoveringText` draws them with
    // `drawGradientRect`).
    let inner_h = h + 2.0 * pad - 2.0 * scale;
    let top = y - pad + scale;
    gradient_column(
        draw,
        [x - pad, top],
        [scale, inner_h],
        BORDER_TOP,
        BORDER_BOTTOM,
    );
    gradient_column(
        draw,
        [x + w + pad - scale, top],
        [scale, inner_h],
        BORDER_TOP,
        BORDER_BOTTOM,
    );
    draw.rect(
        Rect::new(x - pad, y - pad, w + 2.0 * pad, scale),
        border_top,
    );
    draw.rect(
        Rect::new(x - pad, y + h + pad - scale, w + 2.0 * pad, scale),
        border_bottom,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DrawCommand;

    #[test]
    fn vanilla_colours_reach_the_target_as_stored() {
        // The target is not sRGB, so the 8-bit values of the reference are the
        // channels as they are: 0x10 / 255 is 0.0625.
        assert!((BACKGROUND[0] - 0.0625).abs() < 0.001);
        assert_eq!(BACKGROUND[3], 0.94);
        assert_eq!(rgba(0xFF_FF_FF, 1.0), [1.0, 1.0, 1.0, 1.0]);
        assert!((rgba(0x55_55_FF, 1.0)[0] - 0.333).abs() < 0.001);
    }

    #[test]
    fn a_gradient_column_has_one_strip_per_gui_pixel_and_ends_on_the_borders() {
        let mut draw = DrawList::new();
        // Scale 2: a 2 px wide column, 20 px tall = 10 GUI pixel rows.
        gradient_column(
            &mut draw,
            [0.0, 0.0],
            [2.0, 20.0],
            BORDER_TOP,
            BORDER_BOTTOM,
        );
        assert_eq!(draw.len(), 10);
        let colors: Vec<Color> = draw
            .commands()
            .iter()
            .filter_map(|c| match c {
                DrawCommand::Rect { color, .. } => Some(*color),
                _ => None,
            })
            .collect();
        assert!(colors[0][2] > colors[9][2], "blue fades towards the bottom");
        assert!((colors[0][2] - BORDER_TOP[2]).abs() < 0.1);
    }

    #[test]
    fn the_box_flips_left_and_up_at_the_screen_edges() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        assert_eq!(
            tooltip_origin([100.0, 100.0], [50.0, 20.0], viewport, 2.0),
            [124.0, 76.0]
        );
        // Right edge: moved to the left of the pointer.
        assert_eq!(
            tooltip_origin([790.0, 100.0], [50.0, 20.0], viewport, 2.0)[0],
            790.0 - 56.0 - 50.0 + 24.0
        );
        // Bottom edge: pushed up.
        assert_eq!(
            tooltip_origin([100.0, 598.0], [50.0, 20.0], viewport, 2.0)[1],
            600.0 - 20.0 - 12.0
        );
    }

    #[test]
    fn the_text_block_is_taller_after_the_title_gap() {
        assert_eq!(tooltip_height(1, TITLE_GAP), 8.0);
        assert_eq!(tooltip_height(2, TITLE_GAP), 20.0);
        assert_eq!(tooltip_height(4, TITLE_GAP), 40.0);
    }

    const VIEWPORT: Rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 800.0,
        height: 600.0,
    };

    #[test]
    fn a_box_that_fits_stays_where_vanilla_puts_it_and_leaves_the_wheel() {
        let mut scroll = TooltipScroll::default();
        let at = scroll.place([124.0, 76.0], [50.0, 20.0], VIEWPORT, 2.0);
        assert_eq!(at, [124.0, 76.0]);
        assert!(!scroll.wheel(1.0, false));
        assert!(!scroll.wheel(1.0, true));
    }

    #[test]
    fn a_box_that_an_edge_cuts_but_that_fits_is_brought_back_inside() {
        let mut scroll = TooltipScroll::default();
        let at = scroll.place([-90.0, -10.0], [400.0, 100.0], VIEWPORT, 2.0);
        assert_eq!(at, [8.0, 8.0]);
        assert!(!scroll.wheel(1.0, true));
    }

    #[test]
    fn a_tall_box_opens_on_its_title_and_scrolls_to_its_last_row() {
        let mut scroll = TooltipScroll::default();
        let size = [50.0, 1000.0];
        let place = |scroll: &mut TooltipScroll| scroll.place([124.0, -412.0], size, VIEWPORT, 2.0);
        assert_eq!(place(&mut scroll), [124.0, 8.0]);
        assert!(!scroll.wheel(1.0, true), "it is not too wide");
        assert!(scroll.wheel(1.0, false));
        assert_eq!(place(&mut scroll)[1], 8.0 - 20.0);
        assert!(scroll.wheel(1000.0, false));
        assert_eq!(place(&mut scroll)[1] + size[1], 600.0 - 12.0);
        assert!(scroll.wheel(1.0, false), "the end still takes the wheel");
        assert!(scroll.wheel(-1000.0, false));
        assert_eq!(place(&mut scroll)[1], 8.0);
    }

    #[test]
    fn a_wide_box_scrolls_sideways_only() {
        let mut scroll = TooltipScroll::default();
        let size = [1000.0, 20.0];
        scroll.place([-956.0, 76.0], size, VIEWPORT, 2.0);
        assert!(!scroll.wheel(1.0, false));
        assert!(scroll.wheel(1000.0, true));
        let at = scroll.place([-956.0, 76.0], size, VIEWPORT, 2.0);
        assert_eq!(at, [800.0 - 8.0 - 1000.0, 76.0]);
    }

    #[test]
    fn a_text_that_shrinks_pulls_the_offset_back() {
        let mut scroll = TooltipScroll::default();
        scroll.place([0.0; 2], [50.0, 1000.0], VIEWPORT, 1.0);
        scroll.wheel(1000.0, false);
        scroll.place([0.0; 2], [50.0, 595.0], VIEWPORT, 1.0);
        assert_eq!(scroll.offset[1], 5.0);
    }

    #[test]
    fn rows_off_the_screen_are_not_drawn() {
        let row = vec![StyledRun::plain("a", [1.0; 4])];
        let mut ui = Ui::new(VIEWPORT);
        scrolled_tooltip(
            &mut ui,
            &FontAtlas::fallback(),
            VIEWPORT,
            1.0,
            [0.0; 2],
            &vec![row; 500],
            false,
            &mut TooltipScroll::default(),
        );
        let texts = ui
            .draw()
            .commands()
            .iter()
            .filter(|c| matches!(c, DrawCommand::Text { .. }))
            .count();
        // Sixty rows of ten pixels, each with its shadow.
        assert!((100..=124).contains(&texts), "{texts}");
    }
}

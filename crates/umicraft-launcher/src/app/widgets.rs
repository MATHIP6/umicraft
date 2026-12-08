// SPDX-License-Identifier: MIT OR Apache-2.0

//! The window's hand-drawn controls (design §4.6 to §4.9): each one allocates
//! its exact rectangle and paints itself, so the design's values hold without
//! touching egui's global style.

use std::sync::Arc;

use eframe::egui::{
    self, text::CCursor, text::LayoutJob, Color32, CornerRadius, CursorIcon, FontId, Galley,
    ImageSource, OpenUrl, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, TextFormat, Vec2,
    WidgetInfo,
};

use super::assets;
use super::theme::{
    self, ACCENT, ACCENT_HIGHLIGHT, ACCENT_HOVER, ACCENT_PRESSED, BORDER, BORDER_HOVER, CONTROL_BG,
    CONTROL_HOVER, CONTROL_PRESSED, DISABLED_OPACITY, FADE, FOCUS_RING, LINK, LINK_HOVER,
    PROGRESS_FILL, PROGRESS_TRACK, RADIUS_CONTROL, RADIUS_PROGRESS, TEXT, TEXT_CONTROL, WHITE,
};

/// One run of text with its own font and colour.
pub struct Span<'a> {
    pub text: &'a str,
    pub font: FontId,
    pub color: Color32,
}

impl<'a> Span<'a> {
    pub fn new(text: &'a str, font: FontId, color: Color32) -> Self {
        Self { text, font, color }
    }
}

/// Lays out `spans` with `line_height`, wrapped at `max_width` and cut with
/// `…` after `max_rows` rows (`usize::MAX` for no limit); one row never wraps.
pub fn layout(
    ui: &egui::Ui,
    spans: &[Span<'_>],
    line_height: Option<f32>,
    max_width: f32,
    max_rows: usize,
) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    for span in spans {
        job.append(
            span.text,
            0.0,
            TextFormat {
                font_id: span.font.clone(),
                color: span.color,
                line_height,
                ..TextFormat::default()
            },
        );
    }
    job.wrap.max_width = max_width;
    job.wrap.max_rows = max_rows;
    job.wrap.break_anywhere = max_rows == 1;
    job.wrap.overflow_character = Some('…');
    ui.painter().layout_job(job)
}

/// A single line of `text`, not wrapped.
pub fn line(ui: &egui::Ui, text: &str, font: FontId, color: Color32) -> Arc<Galley> {
    layout(
        ui,
        &[Span::new(text, font, color)],
        None,
        f32::INFINITY,
        usize::MAX,
    )
}

/// Draws `galley` with its left edge at `x` and its middle at `center_y`.
pub fn paint_centered(ui: &egui::Ui, galley: Arc<Galley>, x: f32, center_y: f32) -> Rect {
    let rect = Rect::from_min_size(
        Pos2::new(x, center_y - galley.size().y / 2.0),
        galley.size(),
    );
    ui.painter().galley(rect.min, galley, TEXT);
    rect
}

/// Paints a white SVG icon tinted `tint`, `size` points wide, centred on
/// `center`.
pub fn icon(ui: &egui::Ui, source: ImageSource<'static>, center: Pos2, size: f32, tint: Color32) {
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    egui::Image::new(source)
        .tint(tint)
        .fit_to_exact_size(rect.size())
        .paint_at(ui, rect);
}

/// The logo, `width` points wide, with its top left corner at `min`.
pub fn mark(ui: &egui::Ui, min: Pos2, width: f32, tint: Color32) -> Rect {
    let rect = Rect::from_min_size(min, Vec2::new(width, width * assets::MARK_RATIO));
    egui::Image::new(assets::MARK)
        .tint(tint)
        .fit_to_exact_size(rect.size())
        .paint_at(ui, rect);
    rect
}

/// A spinner of `size` points centred on `center`.
pub fn spinner(ui: &mut egui::Ui, center: Pos2, size: f32, color: Color32) {
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    ui.put(rect, egui::Spinner::new().size(size).color(color));
}

/// `color` at `opacity`.
pub fn faded(color: Color32, opacity: f32) -> Color32 {
    color.gamma_multiply(opacity)
}

/// How far a control is into its hover fade, `0.0` to `1.0`.
fn hover_amount(ui: &egui::Ui, response: &Response, enabled: bool) -> f32 {
    ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && response.hovered(),
        FADE,
    )
}

/// The keyboard focus ring around `rect`, only while the keyboard drives the
/// focus.
fn focus_ring(ui: &egui::Ui, response: &Response, rect: Rect, radius: u8, keyboard: bool) {
    if keyboard && response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(radius.saturating_add(2)),
            Stroke::new(2.0, FOCUS_RING),
            StrokeKind::Outside,
        );
    }
}

/// Allocates `rect` for a button labelled `label`: clickable when `enabled`,
/// with a hand cursor and an accessible name.
fn button_response(ui: &mut egui::Ui, rect: Rect, label: &str, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut response = ui.allocate_rect(rect, sense);
    if enabled {
        response = response.on_hover_cursor(CursorIcon::PointingHand);
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    response
}

/// What Play shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayLook {
    Enabled,
    Disabled,
    Launching,
}

/// The Play button (design §4.6).
pub fn play_button(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    look: PlayLook,
    keyboard: bool,
) -> Response {
    let enabled = look == PlayLook::Enabled;
    let response = button_response(ui, rect, label, enabled);
    let hover = hover_amount(ui, &response, enabled);
    let fill = match look {
        PlayLook::Launching => ACCENT_PRESSED,
        _ if response.is_pointer_button_down_on() && enabled => ACCENT_PRESSED,
        _ => ACCENT.lerp_to_gamma(ACCENT_HOVER, hover),
    };
    let opacity = if look == PlayLook::Disabled {
        DISABLED_OPACITY
    } else {
        1.0
    };
    let painter = ui.painter();
    let radius = CornerRadius::same(RADIUS_CONTROL);
    painter.rect_filled(rect, radius, faded(fill, opacity));
    let highlight = Rect::from_min_size(
        rect.min + Vec2::new(f32::from(RADIUS_CONTROL), 0.0),
        Vec2::new(rect.width() - 2.0 * f32::from(RADIUS_CONTROL), 1.0),
    );
    painter.rect_filled(highlight, 0, faded(ACCENT_HIGHLIGHT, opacity));

    let label = line(ui, label, theme::semibold(17.0), faded(WHITE, opacity));
    let content = 14.0 + 10.0 + label.size().x;
    let x = rect.center().x - content / 2.0;
    let icon_center = Pos2::new(x + 7.0, rect.center().y);
    if look == PlayLook::Launching {
        spinner(ui, icon_center, 16.0, WHITE);
    } else {
        icon(ui, assets::PLAY, icon_center, 14.0, faded(WHITE, opacity));
    }
    paint_centered(ui, label, x + 24.0, rect.center().y);
    focus_ring(ui, &response, rect, RADIUS_CONTROL, keyboard);
    response
}

/// The colours of a secondary control at rest, hovered or pressed (§4.9).
pub struct SecondaryLook {
    pub fill: Color32,
    pub border: Color32,
    pub text: Color32,
}

impl SecondaryLook {
    fn of(hover: f32, pressed: bool, open: bool, opacity: f32) -> Self {
        let (fill, border, text) = if pressed {
            (CONTROL_PRESSED, BORDER_HOVER, TEXT_CONTROL)
        } else if open {
            (CONTROL_HOVER, ACCENT, TEXT)
        } else {
            (
                CONTROL_BG.lerp_to_gamma(CONTROL_HOVER, hover),
                BORDER.lerp_to_gamma(BORDER_HOVER, hover),
                TEXT_CONTROL.lerp_to_gamma(TEXT, hover),
            )
        };
        Self {
            fill: faded(fill, opacity),
            border: faded(border, opacity),
            text: faded(text, opacity),
        }
    }
}

/// Draws a secondary control's surface in `rect` and returns its colours.
/// `open` keeps the hovered look with an accent border (the channel selector
/// while its menu is open).
pub fn secondary_surface(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    enabled: bool,
    open: bool,
    keyboard: bool,
) -> (Response, SecondaryLook) {
    let response = button_response(ui, rect, label, enabled);
    let hover = hover_amount(ui, &response, enabled);
    let pressed = enabled && response.is_pointer_button_down_on();
    let opacity = if enabled { 1.0 } else { DISABLED_OPACITY };
    let look = SecondaryLook::of(hover, pressed, open, opacity);
    let radius = CornerRadius::same(RADIUS_CONTROL);
    let painter = ui.painter();
    painter.rect_filled(rect, radius, look.fill);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, look.border),
        StrokeKind::Inside,
    );
    focus_ring(ui, &response, rect, RADIUS_CONTROL, keyboard);
    (response, look)
}

/// An optional icon before a secondary button's label: image, size, gap.
pub type LeadingIcon = Option<(ImageSource<'static>, f32, f32)>;

/// The width of a secondary button with `padding` on each side.
pub fn secondary_width(
    ui: &egui::Ui,
    label: &str,
    font: &FontId,
    leading: &LeadingIcon,
    padding: f32,
) -> f32 {
    let text = line(ui, label, font.clone(), TEXT).size().x;
    let icon = leading.as_ref().map_or(0.0, |(_, size, gap)| size + gap);
    2.0 * padding + icon + text
}

/// A secondary button (Retry, Install, Keep): `leading` icon, then `label`
/// in `font`, centred.
pub fn secondary_button(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    font: FontId,
    leading: LeadingIcon,
    keyboard: bool,
) -> Response {
    let (response, look) = secondary_surface(ui, rect, label, true, false, keyboard);
    let galley = line(ui, label, font, look.text);
    let icon_width = leading.as_ref().map_or(0.0, |(_, size, gap)| size + gap);
    let x = rect.center().x - (icon_width + galley.size().x) / 2.0;
    if let Some((source, size, _)) = leading {
        icon(
            ui,
            source,
            Pos2::new(x + size / 2.0, rect.center().y),
            size,
            look.text,
        );
    }
    paint_centered(ui, galley, x + icon_width, rect.center().y);
    response
}

/// A link that opens `url`: `label` then the external icon, right-aligned on
/// `right`, centred on `center_y`. Returns its left edge.
pub fn external_link(
    ui: &mut egui::Ui,
    label: &str,
    url: &str,
    right: f32,
    center_y: f32,
    keyboard: bool,
) -> f32 {
    let probe = line(ui, label, theme::semibold(12.0), LINK);
    let width = probe.size().x + 5.0 + 11.0;
    let rect = Rect::from_min_size(
        Pos2::new(right - width, center_y - probe.size().y / 2.0),
        Vec2::new(width, probe.size().y),
    );
    let response = link_response(ui, rect, label, url);
    let color = LINK.lerp_to_gamma(LINK_HOVER, hover_amount(ui, &response, true));
    let galley = line(ui, label, theme::semibold(12.0), color);
    paint_centered(ui, galley, rect.min.x, center_y);
    icon(
        ui,
        assets::EXTERNAL,
        Pos2::new(rect.max.x - 5.5, center_y),
        11.0,
        color,
    );
    focus_ring(ui, &response, rect, 2, keyboard);
    rect.min.x
}

/// Makes `rect` a link to `url`.
pub fn link_response(ui: &mut egui::Ui, rect: Rect, label: &str, url: &str) -> Response {
    let response = ui
        .allocate_rect(rect, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, label));
    if response.clicked() {
        ui.ctx().open_url(OpenUrl::new_tab(url));
    }
    response
}

/// The screen rectangles of the characters `range` of `galley` drawn at
/// `origin`, one per row.
pub fn char_rects(galley: &Galley, origin: Pos2, range: std::ops::Range<usize>) -> Vec<Rect> {
    let mut rects: Vec<Rect> = Vec::new();
    for index in range {
        let start = galley.pos_from_cursor(CCursor::new(index));
        let end = galley.pos_from_cursor(CCursor::new(index + 1));
        let glyph = Rect::from_min_max(
            start.min,
            Pos2::new(end.min.x.max(start.max.x), start.max.y),
        )
        .translate(origin.to_vec2());
        match rects.last_mut() {
            Some(last) if (last.min.y - glyph.min.y).abs() < 0.5 => *last = last.union(glyph),
            _ => rects.push(glyph),
        }
    }
    rects
}

/// The thin progress bar (design §4.6), `fraction` in `0.0..=1.0`.
pub fn progress_bar(ui: &egui::Ui, rect: Rect, fraction: f32) {
    let painter = ui.painter();
    let radius = CornerRadius::same(RADIUS_PROGRESS);
    painter.rect_filled(rect, radius, PROGRESS_TRACK);
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction > 0.0 {
        let mut fill = rect;
        fill.set_width(rect.width() * fraction);
        painter.rect_filled(fill, radius, PROGRESS_FILL);
    }
}

/// A coloured dot of `diameter` centred on `center`.
pub fn dot(ui: &egui::Ui, center: Pos2, diameter: f32, color: Color32) {
    ui.painter().circle_filled(center, diameter / 2.0, color);
}

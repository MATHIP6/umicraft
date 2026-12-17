// SPDX-License-Identifier: MIT OR Apache-2.0

//! The backend-agnostic draw list produced by one UI frame.
//!
//! The list is deliberately small: rectangles, text runs and clip scopes.
//! `umicraft-render` converts it into overlay vertices and never learns what a
//! widget is. Keeping the boundary this narrow is what lets the same debug
//! screen run in the window and in the headless path.
//!
//! Clip scopes are tracked as they are appended. [`DrawList::pop_clip`]
//! ignores a second pop at depth zero, and [`DrawList::close_clips`] closes
//! whatever is still open when the frame ends. A renderer can therefore
//! assume that every [`DrawCommand::PushClip`] has a matching
//! [`DrawCommand::PopClip`].

use crate::geom::Rect;

/// Straight-alpha RGBA colour, components in `0.0..=1.0`.
pub type Color = [f32; 4];

/// A rectangular region of a GUI texture atlas that can be subdivided into
/// sprite rects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteSheet {
    /// Normalised UV of the top-left corner.
    pub u_min: f32,
    /// Normalised UV of the top-left corner.
    pub v_min: f32,
    /// Normalised UV of the bottom-right corner.
    pub u_max: f32,
    /// Normalised UV of the bottom-right corner.
    pub v_max: f32,
    /// Original pixel width of this texture.
    pub width: u32,
    /// Original pixel height of this texture.
    pub height: u32,
}

impl SpriteSheet {
    /// Creates a new sprite sheet definition.
    #[must_use]
    pub const fn new(
        u_min: f32,
        v_min: f32,
        u_max: f32,
        v_max: f32,
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            u_min,
            v_min,
            u_max,
            v_max,
            width,
            height,
        }
    }

    /// Returns the normalised UV `[u_min, v_min, u_max, v_max]` for a
    /// sub-rectangle defined in texture pixel coordinates.
    #[must_use]
    pub fn sub(&self, x: u32, y: u32, w: u32, h: u32) -> [f32; 4] {
        let u_span = self.u_max - self.u_min;
        let v_span = self.v_max - self.v_min;
        let pw = self.width as f32;
        let ph = self.height as f32;
        [
            self.u_min + x as f32 / pw * u_span,
            self.v_min + y as f32 / ph * v_span,
            self.u_min + (x + w) as f32 / pw * u_span,
            self.v_min + (y + h) as f32 / ph * v_span,
        ]
    }
}

/// The typeface of a text run (ADR-0056).
///
/// Vanilla screens use [`FontFace::Game`]; Umicraft's own screens may use
/// [`FontFace::Brand`], the sans-serif face rasterized from the client pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FontFace {
    /// The game bitmap font (the user's `ascii.png` or the built-in fallback).
    #[default]
    Game,
    /// The Umicraft brand face (Inter SemiBold).
    Brand,
}

/// The visual parameters of a text run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    /// Multiplier applied to the font atlas metrics.
    pub scale: f32,
    /// Straight-alpha RGBA colour.
    pub color: Color,
    /// Clockwise turn in radians around the text origin (the top-left
    /// corner of its first glyph); `0.0` draws upright text. Used by the
    /// tilted splash of the title screen (`GuiMainMenu` rotates by -20
    /// degrees).
    pub rotation: f32,
    /// The typeface; [`FontFace::Game`] by default.
    pub face: FontFace,
    /// Shear every glyph one GUI unit at the top and bottom, as the italic
    /// style of `FontRenderer.renderChar` does: the top edge moves right
    /// and the bottom edge left by `scale` pixels.
    pub italic: bool,
    /// The run is the shadow of another (`drawStringWithShadow`): inline
    /// glyphs (ADR-0112) take their place but are not drawn, as they have no
    /// shadow.
    pub shadow: bool,
}

impl TextStyle {
    /// Creates an upright text style.
    #[must_use]
    pub const fn new(scale: f32, color: Color) -> Self {
        Self {
            scale,
            color,
            rotation: 0.0,
            face: FontFace::Game,
            italic: false,
            shadow: false,
        }
    }

    /// The same style marked as the shadow of another run when `shadow`.
    #[must_use]
    pub const fn with_shadow(mut self, shadow: bool) -> Self {
        self.shadow = shadow;
        self
    }

    /// The same style sheared like vanilla italic text when `italic`.
    #[must_use]
    pub const fn with_italic(mut self, italic: bool) -> Self {
        self.italic = italic;
        self
    }

    /// The same style turned by `radians` around the text origin.
    #[must_use]
    pub const fn rotated(mut self, radians: f32) -> Self {
        self.rotation = radians;
        self
    }

    /// The same style in typeface `face`.
    #[must_use]
    pub const fn with_face(mut self, face: FontFace) -> Self {
        self.face = face;
        self
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        Self::new(1.0, [1.0; 4])
    }
}

/// One draw command in screen-space order.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawCommand {
    /// Fill a rectangle with a solid colour.
    Rect {
        /// Rectangle to fill, in physical pixels.
        rect: Rect,
        /// Straight-alpha RGBA colour.
        color: Color,
    },
    /// Fill a rectangle with rounded corners (ADR-0056).
    ///
    /// The renderer tessellates the corners on the CPU and fades a
    /// one-pixel fringe for anti-aliasing.
    RoundedRect {
        /// Rectangle to fill, in physical pixels.
        rect: Rect,
        /// Corner radius in physical pixels, clamped to half the shorter side.
        radius: f32,
        /// Straight-alpha RGBA colour.
        color: Color,
    },
    /// Stroke the edge of a rounded rectangle, `width` pixels thick and
    /// inwards from the edge, leaving the inside untouched.
    ///
    /// Unlike a rounded fill drawn under another one, it does not add to a
    /// translucent fill laid over it, so a card keeps the colour of its fill
    /// and gets a border of its own.
    RoundedRing {
        /// Rectangle whose edge is stroked, in physical pixels.
        rect: Rect,
        /// Corner radius in physical pixels, clamped to half the shorter side.
        radius: f32,
        /// Thickness of the stroke in physical pixels.
        width: f32,
        /// Straight-alpha RGBA colour.
        color: Color,
    },
    /// Fill a rectangle with a vertical gradient from `top` to `bottom`.
    ///
    /// The renderer interpolates the colours per vertex, so the gradient has
    /// no bands (`Gui.drawGradientRect` shades the same way).
    VerticalGradient {
        /// Rectangle to fill, in physical pixels.
        rect: Rect,
        /// Straight-alpha RGBA colour of the top edge.
        top: Color,
        /// Straight-alpha RGBA colour of the bottom edge.
        bottom: Color,
    },
    /// Fill a straight band of `thickness` pixels from `from` to `to`, at any
    /// angle (the line primitive of mod widgets, API 1.1).
    Segment {
        /// Start of the centre line, in physical pixels.
        from: [f32; 2],
        /// End of the centre line, in physical pixels.
        to: [f32; 2],
        /// Width of the band, in physical pixels.
        thickness: f32,
        /// Straight-alpha RGBA colour.
        color: Color,
    },
    /// Fill a circle, or a ring `thickness` pixels wide inside its edge (the
    /// circle primitive of mod widgets, API 1.4). The renderer tessellates it.
    Circle {
        /// Centre, in physical pixels.
        center: [f32; 2],
        /// Radius, in physical pixels.
        radius: f32,
        /// Width of the ring in physical pixels; `0.0` fills the disc.
        thickness: f32,
        /// Straight-alpha RGBA colour.
        color: Color,
    },
    /// Fill the convex polygon through `points` (the polygon primitive of mod
    /// widgets, API 1.4).
    Polygon {
        /// The corners in order, in physical pixels.
        points: Vec<[f32; 2]>,
        /// Straight-alpha RGBA colour.
        color: Color,
    },
    /// Draw one line of text at `position` (top-left of the first glyph).
    Text {
        /// Top-left position of the text run.
        position: [f32; 2],
        /// UTF-8 text; the renderer maps unknown characters to the fallback.
        text: String,
        /// Scale and colour of the run.
        style: TextStyle,
    },
    /// Draw a sub-region of the GUI texture atlas onto `dst`.
    ///
    /// `src` is `[u_min, v_min, u_max, v_max]` in normalised atlas
    /// coordinates. The renderer samples the RGBA GUI atlas (not the font
    /// atlas) and multiplies by `color` for tinting.
    Image {
        /// Source UV rectangle in the GUI atlas.
        src: [f32; 4],
        /// Destination rectangle in physical pixels.
        dst: Rect,
        /// Tint colour multiplied with the texel (white = unmodified).
        color: Color,
    },
    /// Draw a sub-region of the GUI atlas with the inverting blend of the
    /// crosshair (`glBlendFunc(ONE_MINUS_DST_COLOR, ONE_MINUS_SRC_COLOR)`), so
    /// it stays visible on any background.
    InvertedImage {
        /// Source UV rectangle in the GUI atlas.
        src: [f32; 4],
        /// Destination rectangle in physical pixels.
        dst: Rect,
    },
    /// Draw a sub-region of the RGBA texture the client registered with the
    /// renderer under `key` (a name tag frame, API 1.10). Nothing is drawn
    /// while no texture has that key.
    Texture {
        /// Opaque texture key chosen by the client.
        key: u64,
        /// Source UV rectangle in the texture.
        src: [f32; 4],
        /// Destination rectangle in physical pixels.
        dst: Rect,
        /// Tint colour multiplied with the texel (white = unmodified).
        color: Color,
    },
    /// Draw the item icon registered under `key` into `dst`.
    ///
    /// `key` is an opaque, client-chosen identifier that the renderer maps to
    /// a slot of its icon atlas; the UI never interprets it. `glint` asks for
    /// the enchantment glint overlay.
    Item {
        /// Opaque icon key chosen by the client.
        key: u64,
        /// Destination rectangle in physical pixels.
        dst: Rect,
        /// Whether to draw the enchantment glint over the icon.
        glint: bool,
    },
    /// Clip every following command to `rect` until the matching
    /// [`DrawCommand::PopClip`].
    PushClip {
        /// Clip rectangle in physical pixels.
        rect: Rect,
    },
    /// End the most recent clip scope.
    PopClip,
}

/// The ordered commands of one UI frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DrawList {
    commands: Vec<DrawCommand>,
    /// Effective clip rectangles, each already intersected with its parent.
    clips: Vec<Rect>,
    /// How see-through everything appended from now on is, `0.0` (the default)
    /// being not at all; see [`Self::set_opacity`].
    transparency: f32,
}

impl DrawList {
    /// Creates an empty list.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Drops every command, keeping the allocation for the next frame.
    pub fn clear(&mut self) {
        self.commands.clear();
        self.clips.clear();
        self.transparency = 0.0;
    }

    /// Appends a copy of every command of `other`, which must be a complete frame
    /// part: its clips balanced, its opacity already applied to its colours. A
    /// cached part of a frame (the HUD) is laid into the frame with it.
    pub fn extend_from(&mut self, other: &Self) {
        self.commands.extend(other.commands.iter().cloned());
    }

    /// Multiplies the alpha of everything appended from now on by `opacity`
    /// (`0.0..=1.0`), until the next call: a page fades in with it, a row at a
    /// time. `1.0` draws as usual and a frame starts there.
    pub fn set_opacity(&mut self, opacity: f32) {
        self.transparency = 1.0 - opacity.clamp(0.0, 1.0);
    }

    /// `color` with the current opacity applied.
    fn faded(&self, color: Color) -> Color {
        [
            color[0],
            color[1],
            color[2],
            color[3] * (1.0 - self.transparency),
        ]
    }

    /// True when the frame would draw nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// Number of commands in the list.
    #[must_use]
    pub fn len(&self) -> usize {
        self.commands.len()
    }

    /// Number of commands the list can hold without reallocating.
    ///
    /// This is exposed so tests and benchmarks can verify that [`Self::clear`]
    /// reuses the frame allocation instead of dropping it.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.commands.capacity()
    }

    /// Number of clip scopes that are currently open.
    #[must_use]
    pub fn clip_depth(&self) -> usize {
        self.clips.len()
    }

    /// The effective clip of the innermost scope, already intersected with
    /// every enclosing clip, or `None` when no scope is open.
    ///
    /// The UI uses this for hit testing, so a widget can push a clip directly
    /// on the draw list and the pointer test follows it.
    #[must_use]
    pub fn clip_rect(&self) -> Option<Rect> {
        self.clips.last().copied()
    }

    /// Borrows the commands in draw order.
    #[must_use]
    pub fn commands(&self) -> &[DrawCommand] {
        &self.commands
    }

    /// Appends a solid rectangle.
    pub fn rect(&mut self, rect: Rect, color: Color) {
        let color = self.faded(color);
        self.commands.push(DrawCommand::Rect { rect, color });
    }

    /// Appends a rectangle with corners rounded by `radius` pixels.
    pub fn rounded_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        let color = self.faded(color);
        self.commands.push(DrawCommand::RoundedRect {
            rect,
            radius,
            color,
        });
    }

    /// Appends a band `thickness` pixels wide along the line from `from` to `to`.
    pub fn segment(&mut self, from: [f32; 2], to: [f32; 2], thickness: f32, color: Color) {
        let color = self.faded(color);
        self.commands.push(DrawCommand::Segment {
            from,
            to,
            thickness,
            color,
        });
    }

    /// Appends a circle of `radius` pixels around `center`: filled when
    /// `thickness` is `0.0`, else a ring that wide inside its edge.
    pub fn circle(&mut self, center: [f32; 2], radius: f32, thickness: f32, color: Color) {
        let color = self.faded(color);
        self.commands.push(DrawCommand::Circle {
            center,
            radius,
            thickness,
            color,
        });
    }

    /// Appends the filled convex polygon through `points`.
    pub fn polygon(&mut self, points: impl Into<Vec<[f32; 2]>>, color: Color) {
        let color = self.faded(color);
        self.commands.push(DrawCommand::Polygon {
            points: points.into(),
            color,
        });
    }

    /// Appends the stroke of a rounded rectangle's edge: `width` pixels thick,
    /// inwards from the edge, with corners rounded by `radius` pixels.
    pub fn rounded_ring(&mut self, rect: Rect, radius: f32, width: f32, color: Color) {
        let color = self.faded(color);
        self.commands.push(DrawCommand::RoundedRing {
            rect,
            radius,
            width,
            color,
        });
    }

    /// Appends a rectangle shaded from `top` to `bottom`.
    pub fn vertical_gradient(&mut self, rect: Rect, top: Color, bottom: Color) {
        let (top, bottom) = (self.faded(top), self.faded(bottom));
        self.commands
            .push(DrawCommand::VerticalGradient { rect, top, bottom });
    }

    /// Appends a text run.
    pub fn text(&mut self, position: [f32; 2], text: impl Into<String>, mut style: TextStyle) {
        style.color = self.faded(style.color);
        self.commands.push(DrawCommand::Text {
            position,
            text: text.into(),
            style,
        });
    }

    /// Appends a textured rectangle from the GUI atlas.
    ///
    /// `src` is `[u_min, v_min, u_max, v_max]` in normalised atlas
    /// coordinates. `color` tints the texel (`[1.0; 4]` = unmodified).
    pub fn image(&mut self, src: [f32; 4], dst: Rect, color: Color) {
        let color = self.faded(color);
        self.commands.push(DrawCommand::Image { src, dst, color });
    }

    /// Appends a sub-region of the client texture `key` (see
    /// [`DrawCommand::Texture`]), tinted by `color`.
    pub fn texture(&mut self, key: u64, src: [f32; 4], dst: Rect, color: Color) {
        let color = self.faded(color);
        self.commands.push(DrawCommand::Texture {
            key,
            src,
            dst,
            color,
        });
    }

    /// Appends a textured rectangle drawn with the inverting blend of the
    /// crosshair (MCP `GuiIngame.renderGameOverlay`, blend 775/769).
    pub fn image_inverted(&mut self, src: [f32; 4], dst: Rect) {
        self.commands.push(DrawCommand::InvertedImage { src, dst });
    }

    /// Appends an item icon registered under `key`, drawn into `dst`.
    ///
    /// `glint` adds the enchantment glint. The key is opaque to the UI.
    pub fn item(&mut self, key: u64, dst: Rect, glint: bool) {
        self.commands.push(DrawCommand::Item { key, dst, glint });
    }

    /// Starts a clip scope.
    ///
    /// The command records the intersection with the enclosing scopes, so the
    /// renderer never has to combine them and [`Self::clip_rect`] can answer
    /// hit tests with one rectangle.
    pub fn push_clip(&mut self, rect: Rect) {
        let effective = match self.clips.last() {
            Some(parent) => parent
                .intersect(rect)
                .unwrap_or(Rect::new(parent.x, parent.y, 0.0, 0.0)),
            None => rect,
        };
        self.clips.push(effective);
        self.commands
            .push(DrawCommand::PushClip { rect: effective });
    }

    /// Ends the most recent clip scope.
    ///
    /// A pop without a matching push is ignored instead of emitting an
    /// unbalanced command; the renderer never sees a negative clip depth.
    pub fn pop_clip(&mut self) {
        if self.clips.pop().is_none() {
            return;
        }
        self.commands.push(DrawCommand::PopClip);
    }

    /// Closes every clip scope that is still open.
    ///
    /// This is the frame-end safety net: a widget that forgot a
    /// [`Self::pop_clip`] cannot leak its clip into the next frame, and the
    /// list stays balanced for the renderer.
    pub fn close_clips(&mut self) {
        while !self.clips.is_empty() {
            self.pop_clip();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DrawCommand, DrawList, TextStyle};
    use crate::geom::Rect;

    #[test]
    fn commands_keep_their_order() {
        let mut list = DrawList::new();
        list.push_clip(Rect::new(0.0, 0.0, 10.0, 10.0));
        list.rect(Rect::new(1.0, 1.0, 2.0, 2.0), [1.0, 0.0, 0.0, 1.0]);
        list.text([2.0, 3.0], "hello", TextStyle::default());
        list.pop_clip();

        assert_eq!(list.len(), 4);
        assert!(matches!(list.commands()[0], DrawCommand::PushClip { .. }));
        assert!(matches!(list.commands()[3], DrawCommand::PopClip));
    }

    #[test]
    fn vertical_gradient_appends_its_command() {
        let mut list = DrawList::new();
        let rect = Rect::new(0.0, 0.0, 4.0, 8.0);
        list.vertical_gradient(rect, [1.0; 4], [0.0; 4]);
        assert_eq!(
            list.commands(),
            [DrawCommand::VerticalGradient {
                rect,
                top: [1.0; 4],
                bottom: [0.0; 4]
            }]
        );
    }

    #[test]
    fn item_appends_an_item_command() {
        let mut list = DrawList::new();
        let dst = Rect::new(1.0, 2.0, 16.0, 16.0);
        list.item(7, dst, true);
        assert_eq!(
            list.commands(),
            [DrawCommand::Item {
                key: 7,
                dst,
                glint: true
            }]
        );
    }

    #[test]
    fn clear_keeps_the_list_empty() {
        let mut list = DrawList::new();
        list.rect(Rect::ZERO, [1.0; 4]);
        list.clear();
        assert!(list.is_empty());
        assert_eq!(list.len(), 0);
    }

    #[test]
    fn clear_keeps_the_allocation() {
        let mut list = DrawList::new();
        list.rect(Rect::new(1.0, 2.0, 3.0, 4.0), [1.0; 4]);
        let capacity = list.capacity();
        assert!(capacity > 0);
        list.clear();
        assert_eq!(list.capacity(), capacity);
    }

    #[test]
    fn clips_are_balanced_and_stray_pops_are_ignored() {
        let mut list = DrawList::new();
        list.pop_clip();
        assert!(list.is_empty());
        assert_eq!(list.clip_depth(), 0);

        list.push_clip(Rect::new(0.0, 0.0, 10.0, 10.0));
        list.push_clip(Rect::new(2.0, 2.0, 4.0, 4.0));
        list.pop_clip();
        assert_eq!(list.clip_depth(), 1);
        list.close_clips();
        assert_eq!(list.clip_depth(), 0);
        assert_eq!(list.len(), 4);
        assert_eq!(
            list.commands()
                .iter()
                .filter(|command| matches!(command, DrawCommand::PushClip { .. }))
                .count(),
            list.commands()
                .iter()
                .filter(|command| matches!(command, DrawCommand::PopClip))
                .count()
        );
    }

    #[test]
    fn clear_resets_the_clip_depth() {
        let mut list = DrawList::new();
        list.push_clip(Rect::new(0.0, 0.0, 10.0, 10.0));
        list.clear();
        assert_eq!(list.clip_depth(), 0);
        list.pop_clip();
        assert!(list.is_empty());
    }

    #[test]
    fn nested_clips_record_the_intersection() {
        let mut list = DrawList::new();
        list.push_clip(Rect::new(0.0, 0.0, 100.0, 100.0));
        assert_eq!(list.clip_rect(), Some(Rect::new(0.0, 0.0, 100.0, 100.0)));
        list.push_clip(Rect::new(50.0, 40.0, 100.0, 100.0));
        assert_eq!(list.clip_rect(), Some(Rect::new(50.0, 40.0, 50.0, 60.0)));
        assert!(matches!(
            list.commands()[1],
            DrawCommand::PushClip { rect } if rect == Rect::new(50.0, 40.0, 50.0, 60.0)
        ));
        list.pop_clip();
        assert_eq!(list.clip_rect(), Some(Rect::new(0.0, 0.0, 100.0, 100.0)));
        list.close_clips();
        assert_eq!(list.clip_rect(), None);
    }
}

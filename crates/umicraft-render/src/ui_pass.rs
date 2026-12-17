// SPDX-License-Identifier: MIT OR Apache-2.0

//! Conversion of an [`umicraft_ui::DrawList`] into overlay vertices.
//!
//! The UI crate builds a backend-agnostic draw list of rectangles, text runs
//! and clip scopes (ADR-0006). This module turns that list into the same
//! [`OverlayVertex`] stream the debug overlay already uses, so both share one
//! pipeline, one vertex format and one font texture slot.
//!
//! # Clipping
//!
//! Clipping is performed **on the CPU** while the vertices are generated
//! rather than with `wgpu::RenderPass::set_scissor_rect`. A scissor rectangle
//! is part of the render-pass state, so supporting ordered, nested scopes
//! would require splitting the frame into one draw call per scissor change and
//! rebuilding the pass state around each one. CPU clipping instead:
//!
//! - keeps the whole UI in a single draw call, in command order;
//! - intersects nested scopes for free and can represent an empty
//!   intersection by emitting no geometry at all;
//! - is unit-testable without a GPU, which the M4 acceptance suite needs.
//!
//! Glyph quads that are only partially visible have their UVs adjusted
//! proportionally, so a clipped glyph still samples the right part of its
//! cell. Rectangles sample the atlas white texel, whose UV is the same for all
//! four corners.
//!
//! # Brand text and rounded rectangles (ADR-0056)
//!
//! Text with [`FontFace::Brand`] is laid out with the atlas given to
//! [`UiPass::set_brand_atlas`] and goes to its own [`UiBatchKind::BrandFont`]
//! batch, because it samples another texture with another filter; without a brand
//! atlas it is drawn with the game font. Rounded rectangles are tessellated here
//! into triangles over the game atlas white texel: a fill plus a one-pixel ring
//! whose vertex alpha falls to zero, which antialiases the edge without a shader.
//! Their triangles are clipped to the scope with Sutherland-Hodgman, since the
//! alpha ramp cannot be cut by shrinking a quad.
//!
//! The base clip is the viewport: geometry outside the render target is never
//! emitted, exactly as a scissor rectangle covering the target would do.

use std::f32::consts::{FRAC_PI_2, PI};

use thiserror::Error;
use umicraft_ui::inline_glyphs::InlineGlyph;
use umicraft_ui::{DrawCommand, DrawList, FontAtlas, FontFace, Glyph, Rect, TextStyle};

use crate::font;
use crate::overlay::{Overlay, OverlayVertex};

/// Errors from validating a [`FontAtlas`] before uploading it as a texture.
#[derive(Debug, Error, PartialEq)]
pub enum FontAtlasError {
    /// One of the atlas dimensions is zero.
    #[error("font atlas must have a non-zero width and height")]
    EmptySize,
    /// The pixel count of the atlas does not match `width × height`.
    #[error("font atlas has {actual} pixels, expected {expected} for {width}x{height}")]
    PixelCount {
        /// Declared atlas width.
        width: u32,
        /// Declared atlas height.
        height: u32,
        /// `width × height`, the expected pixel count.
        expected: usize,
        /// Length of [`FontAtlas::pixels`].
        actual: usize,
    },
    /// `width × height` does not fit in a `usize`.
    #[error("font atlas size {width}x{height} overflows a pixel count")]
    SizeOverflow {
        /// Declared atlas width.
        width: u32,
        /// Declared atlas height.
        height: u32,
    },
    /// The atlas is larger than the device's maximum 2D texture dimension.
    #[error("font atlas {width}x{height} exceeds the device limit of {max} texels")]
    TooLarge {
        /// Declared atlas width.
        width: u32,
        /// Declared atlas height.
        height: u32,
        /// `wgpu::Limits::max_texture_dimension_2d` of the device.
        max: u32,
    },
    /// The white UV rectangle is not a finite, normalised, non-empty rectangle.
    #[error("font atlas white UV {0:?} is not a normalised rectangle")]
    InvalidWhiteUv([f32; 4]),
}

/// Builds the original 3×5 fallback font as a [`FontAtlas`].
///
/// The atlas is the one committed to the repository (spec §3): 8 columns ×
/// 8 rows of 4×6 cells, with slot 63 solid white for rectangles. Its metrics
/// match [`Overlay::text`], so the M3 HUD keeps its exact glyph boxes, advance
/// and line height when it samples this atlas.
///
/// Printable ASCII is covered; lowercase characters sample their uppercase
/// cell, as the built-in font has no lowercase forms. Newlines are layout,
/// not glyphs, and are handled by the draw pass.
#[must_use]
pub fn fallback_atlas() -> FontAtlas {
    let mut glyphs = Vec::with_capacity(0x7e - 0x20 + 1);
    for code in 0x20_u8..=0x7e {
        let character = char::from(code);
        let (uv_min, uv_max) = font::cell_uv(font::slot(character));
        glyphs.push(Glyph {
            character,
            uv_min,
            uv_max,
            advance: font::CELL_WIDTH as f32,
            pen: font::CELL_WIDTH as f32,
            scale: 1.0,
        });
    }
    let (white_min, white_max) = font::cell_uv(font::WHITE_SLOT);
    FontAtlas::new(
        font::ATLAS_WIDTH,
        font::ATLAS_HEIGHT,
        font::atlas(),
        glyphs,
        (font::CELL_HEIGHT + 2) as f32,
        [white_min[0], white_min[1], white_max[0], white_max[1]],
    )
}

/// Checks the invariants needed to upload an atlas as an R8 texture.
///
/// The renderer calls this on every externally supplied atlas so a malformed
/// PNG cannot reach `wgpu` validation or an out-of-bounds pixel read.
///
/// # Errors
///
/// Returns the matching [`FontAtlasError`] when a dimension is zero, the
/// pixel buffer length is wrong, the size overflows or exceeds the device
/// limit, or the white UV rectangle is not normalised.
pub(crate) fn validate_font_atlas(
    atlas: &FontAtlas,
    max_texture_dimension: u32,
) -> Result<(), FontAtlasError> {
    if atlas.width == 0 || atlas.height == 0 {
        return Err(FontAtlasError::EmptySize);
    }
    let expected = usize::try_from(atlas.width)
        .ok()
        .and_then(|width| {
            usize::try_from(atlas.height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .ok_or(FontAtlasError::SizeOverflow {
            width: atlas.width,
            height: atlas.height,
        })?;
    if atlas.pixels.len() != expected {
        return Err(FontAtlasError::PixelCount {
            width: atlas.width,
            height: atlas.height,
            expected,
            actual: atlas.pixels.len(),
        });
    }
    if atlas.width > max_texture_dimension || atlas.height > max_texture_dimension {
        return Err(FontAtlasError::TooLarge {
            width: atlas.width,
            height: atlas.height,
            max: max_texture_dimension,
        });
    }
    let [u_min, v_min, u_max, v_max] = atlas.white_uv;
    let normalised = [u_min, v_min, u_max, v_max]
        .iter()
        .all(|value| value.is_finite())
        && u_min >= 0.0
        && v_min >= 0.0
        && u_max <= 1.0
        && v_max <= 1.0
        && u_max > u_min
        && v_max > v_min;
    if !normalised {
        return Err(FontAtlasError::InvalidWhiteUv(atlas.white_uv));
    }
    Ok(())
}

/// Which pipeline a batch of vertices should be drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiBatchKind {
    /// Font atlas pipeline (R8, coverage threshold).
    Font,
    /// The brand font atlas: R8 coverage sampled with linear filtering and
    /// used as a smooth alpha, bound to the second font texture.
    BrandFont,
    /// GUI atlas pipeline (RGBA, direct sampling).
    Gui,
    /// The GUI atlas drawn with the inverting blend of the crosshair.
    GuiInverted,
    /// The same pipeline as [`UiBatchKind::Gui`], bound to the item icon
    /// atlas instead of the GUI texture.
    Icon,
    /// The enchantment glint over the icon quad just before it: the same
    /// vertex layout, but the vertex colour carries the icon's atlas UV
    /// rectangle `[u_min, v_min, u_max, v_max]` so the shader can place the
    /// glint inside the icon. Skipped while no glint texture is uploaded.
    IconGlint,
    /// The same pipeline as [`UiBatchKind::Gui`], bound to image `image` of
    /// inline glyph set `set` (ADR-0112). Skipped while that image is not
    /// uploaded.
    Inline {
        /// The set, `0..4`.
        set: u8,
        /// The image of the set, `0..4`.
        image: u8,
    },
    /// The same pipeline as [`UiBatchKind::Gui`], bound to the client texture
    /// `key` (a name tag frame, ADR-0113). Skipped while no texture has it.
    Texture {
        /// The key the client gave the texture.
        key: u64,
    },
}

/// One contiguous run of vertices drawn with the same pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiBatch {
    /// Which pipeline to use.
    pub kind: UiBatchKind,
    /// Index of the first vertex in the combined buffer.
    pub first: u32,
    /// Number of vertices in this batch.
    pub count: u32,
}

/// Turns one [`DrawList`] into overlay vertices.
///
/// The pass owns a reusable vertex buffer: [`UiPass::rebuild`] clears it and
/// walks the draw list in command order, so a steady-state frame performs no
/// allocation. The resulting vertices are in the same NDC space and use the
/// same [`OverlayVertex`] layout as [`Overlay`], and therefore draw with the
/// existing overlay pipeline.
///
/// `Image` commands produce vertices in a separate batch that the renderer
/// draws with the GUI overlay pipeline instead of the font pipeline.
///
/// # Example
///
/// ```
/// use umicraft_render::{fallback_atlas, UiPass};
/// use umicraft_ui::{DrawList, Rect};
///
/// let mut list = DrawList::new();
/// list.rect(Rect::new(0.0, 0.0, 10.0, 10.0), [1.0, 0.0, 0.0, 1.0]);
///
/// let mut pass = UiPass::new(64, 64);
/// pass.rebuild(&list, &fallback_atlas());
/// assert_eq!(pass.vertex_count(), 6);
/// ```
#[derive(Debug, Clone)]
pub struct UiPass {
    width: f32,
    height: f32,
    overlay: Overlay,
    clip: Option<Rect>,
    clip_stack: Vec<Option<Rect>>,
    batches: Vec<UiBatch>,
    /// Atlas of [`FontFace::Brand`] text; `None` draws it with the game font.
    brand: Option<FontAtlas>,
    /// Scratch polygons of the rounded-rectangle clipper, reused every frame.
    polygon: Vec<FringeVertex>,
    clipped: Vec<FringeVertex>,
    /// Scratch corners of a mod's polygon or of a disc, reused every frame.
    shape: Vec<FringeVertex>,
}

impl UiPass {
    /// Creates an empty UI pass for a `width`×`height` physical-pixel target.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let pixel_width = width.max(1);
        let pixel_height = height.max(1);
        let width = pixel_width as f32;
        let height = pixel_height as f32;
        Self {
            width,
            height,
            overlay: Overlay::new(pixel_width, pixel_height),
            clip: Some(Rect::new(0.0, 0.0, width, height)),
            clip_stack: Vec::new(),
            batches: Vec::new(),
            brand: None,
            polygon: Vec::new(),
            clipped: Vec::new(),
            shape: Vec::new(),
        }
    }

    /// Sets the atlas that [`FontFace::Brand`] text is laid out and drawn
    /// with, or `None` to draw it with the game atlas again.
    ///
    /// The renderer calls this from `Renderer::set_brand_font`; the atlas must
    /// be the one bound as the brand texture, since glyph UVs refer to it.
    pub fn set_brand_atlas(&mut self, atlas: Option<FontAtlas>) {
        self.brand = atlas;
    }

    /// Updates the viewport size, drops the old vertices and resets the clip
    /// to the new viewport.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1) as f32;
        self.height = height.max(1) as f32;
        self.overlay.resize(width, height);
        self.clear();
    }

    /// Drops all vertices and clip scopes.
    pub fn clear(&mut self) {
        self.overlay.clear();
        self.clip = Some(Rect::new(0.0, 0.0, self.width, self.height));
        self.clip_stack.clear();
        self.batches.clear();
    }

    /// True when the last rebuild produced no geometry.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.overlay.is_empty()
    }

    /// Number of vertices produced by the last rebuild.
    #[must_use]
    pub fn vertex_count(&self) -> u32 {
        self.overlay.vertex_count()
    }

    /// Borrows the vertices produced by the last rebuild.
    #[must_use]
    pub fn vertices(&self) -> &[OverlayVertex] {
        self.overlay.vertices()
    }

    /// Rebuilds the vertex list from `draw_list` in command order.
    ///
    /// Rectangles are filled with the atlas white texel; text runs use the
    /// glyph UVs and advances of `atlas`. A character the atlas does not know
    /// uses the replacement glyph returned by [`FontAtlas::glyph_or_fallback`],
    /// so drawing and measurement agree. Control characters other than
    /// `'\n'` have no glyph and no advance. `PushClip` intersects the current
    /// scope with its rectangle, `PopClip` restores the previous one, and an
    /// empty intersection suppresses every command until the scope is popped.
    ///
    /// `Image` commands are interleaved with font commands: each contiguous
    /// run of the same pipeline kind becomes one [`UiBatch`], available via
    /// [`UiPass::batches`].
    pub fn rebuild(&mut self, draw_list: &DrawList, atlas: &FontAtlas) {
        self.rebuild_with_icons(draw_list, atlas, &|_| None);
    }

    /// Like [`UiPass::rebuild`], and draws `Item` commands from the icon
    /// atlas: `icon_uv` maps an icon key to its `[u_min, v_min, u_max,
    /// v_max]` rectangle, or `None` while the icon is not rendered (the item
    /// is skipped).
    pub fn rebuild_with_icons(
        &mut self,
        draw_list: &DrawList,
        atlas: &FontAtlas,
        icon_uv: &dyn Fn(u64) -> Option<[f32; 4]>,
    ) {
        umicraft_core::profile_scope!("ui_pass rebuild");
        self.clear();
        // Taken so that the brand atlas can be lent to `push_text` while the
        // pass itself is borrowed mutably; put back below.
        let brand = self.brand.take();
        let mut current_kind = UiBatchKind::Font;
        let mut batch_start: u32 = 0;

        for command in draw_list.commands() {
            match command {
                DrawCommand::Rect { rect, color } => {
                    self.flush_batch_if_needed(
                        UiBatchKind::Font,
                        &mut current_kind,
                        &mut batch_start,
                    );
                    self.push_rect(*rect, *color, atlas);
                }
                DrawCommand::RoundedRect {
                    rect,
                    radius,
                    color,
                } => {
                    self.flush_batch_if_needed(
                        UiBatchKind::Font,
                        &mut current_kind,
                        &mut batch_start,
                    );
                    self.push_rounded_rect(*rect, *radius, *color, atlas);
                }
                DrawCommand::Segment {
                    from,
                    to,
                    thickness,
                    color,
                } => {
                    self.flush_batch_if_needed(
                        UiBatchKind::Font,
                        &mut current_kind,
                        &mut batch_start,
                    );
                    self.push_segment([*from, *to], *thickness, *color, atlas);
                }
                DrawCommand::Circle {
                    center,
                    radius,
                    thickness,
                    color,
                } => {
                    self.flush_batch_if_needed(
                        UiBatchKind::Font,
                        &mut current_kind,
                        &mut batch_start,
                    );
                    self.push_circle(*center, *radius, *thickness, *color, atlas);
                }
                DrawCommand::Polygon { points, color } => {
                    self.flush_batch_if_needed(
                        UiBatchKind::Font,
                        &mut current_kind,
                        &mut batch_start,
                    );
                    self.push_polygon(points, *color, atlas);
                }
                DrawCommand::RoundedRing {
                    rect,
                    radius,
                    width,
                    color,
                } => {
                    self.flush_batch_if_needed(
                        UiBatchKind::Font,
                        &mut current_kind,
                        &mut batch_start,
                    );
                    self.push_rounded_ring(*rect, (*radius, *width), *color, atlas);
                }
                DrawCommand::VerticalGradient { rect, top, bottom } => {
                    self.flush_batch_if_needed(
                        UiBatchKind::Font,
                        &mut current_kind,
                        &mut batch_start,
                    );
                    self.push_vertical_gradient(*rect, [*top, *bottom], atlas);
                }
                DrawCommand::Text {
                    position,
                    text,
                    style,
                } => {
                    let (kind, face_atlas) = match (style.face, brand.as_ref()) {
                        (FontFace::Brand, Some(brand)) => (UiBatchKind::BrandFont, brand),
                        _ => (UiBatchKind::Font, atlas),
                    };
                    self.flush_batch_if_needed(kind, &mut current_kind, &mut batch_start);
                    self.push_text(
                        (*position, text, style, face_atlas),
                        kind,
                        (&mut current_kind, &mut batch_start),
                    );
                }
                DrawCommand::Image { src, dst, color } => {
                    self.flush_batch_if_needed(
                        UiBatchKind::Gui,
                        &mut current_kind,
                        &mut batch_start,
                    );
                    self.push_image(*src, *dst, *color);
                }
                DrawCommand::Texture {
                    key,
                    src,
                    dst,
                    color,
                } => {
                    self.flush_batch_if_needed(
                        UiBatchKind::Texture { key: *key },
                        &mut current_kind,
                        &mut batch_start,
                    );
                    self.push_image(*src, *dst, *color);
                }
                DrawCommand::InvertedImage { src, dst } => {
                    self.flush_batch_if_needed(
                        UiBatchKind::GuiInverted,
                        &mut current_kind,
                        &mut batch_start,
                    );
                    self.push_image(*src, *dst, [1.0; 4]);
                }
                DrawCommand::Item { key, dst, glint } => {
                    if let Some(uv) = icon_uv(*key) {
                        self.flush_batch_if_needed(
                            UiBatchKind::Icon,
                            &mut current_kind,
                            &mut batch_start,
                        );
                        self.push_image(uv, *dst, [1.0; 4]);
                        if *glint {
                            self.flush_batch_if_needed(
                                UiBatchKind::IconGlint,
                                &mut current_kind,
                                &mut batch_start,
                            );
                            self.push_image(uv, *dst, uv);
                        }
                    }
                }
                DrawCommand::PushClip { rect } => self.push_clip(*rect),
                DrawCommand::PopClip => self.pop_clip(),
            }
        }

        self.brand = brand;

        // Close the last open batch.
        let total = self.overlay.vertex_count();
        if total > batch_start {
            self.batches.push(UiBatch {
                kind: current_kind,
                first: batch_start,
                count: total - batch_start,
            });
        }
    }

    /// The draw batches produced by the last [`UiPass::rebuild`].
    ///
    /// Each batch records the pipeline kind and the vertex range. The
    /// renderer iterates these, switching between the font and GUI pipelines
    /// as needed.
    #[must_use]
    pub fn batches(&self) -> &[UiBatch] {
        &self.batches
    }

    fn push_rect(&mut self, rect: Rect, color: [f32; 4], atlas: &FontAtlas) {
        let (Some(visible), Some(clip)) = (drawable(rect), self.clip) else {
            return;
        };
        let Some(visible) = visible.intersect(clip) else {
            return;
        };
        let uv = white_texel_uv(atlas);
        self.overlay.push_quad(
            [visible.x, visible.y, visible.width, visible.height],
            uv,
            uv,
            color,
        );
    }

    /// A band `thickness` wide around the line `ends`, as a quad clipped to the
    /// current scope. A degenerate or non-finite line draws nothing.
    fn push_segment(
        &mut self,
        [from, to]: [[f32; 2]; 2],
        thickness: f32,
        color: [f32; 4],
        atlas: &FontAtlas,
    ) {
        let Some(clip) = self.clip else {
            return;
        };
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let length = dx.hypot(dy);
        if !(length.is_finite() && thickness.is_finite()) || length < f32::EPSILON {
            return;
        }
        // There is no anti-aliasing: a band under one pixel would flicker in and
        // out of the pixel grid. It is drawn one pixel wide instead, as faint as
        // the share of the pixel it covers (API 1.4, ADR-0097).
        let (thickness, color) = if thickness < 1.0 {
            let coverage = thickness.max(0.0);
            (1.0, [color[0], color[1], color[2], color[3] * coverage])
        } else {
            (thickness, color)
        };
        let half = thickness / 2.0 / length;
        let (nx, ny) = (-dy * half, dx * half);
        let corner =
            |[x, y]: [f32; 2], side: f32| FringeVertex::opaque_at([x + nx * side, y + ny * side]);
        let corners = [
            corner(from, 1.0),
            corner(to, 1.0),
            corner(to, -1.0),
            corner(from, -1.0),
        ];
        let uv = white_texel_uv(atlas);
        self.emit_polygon(&corners, color, uv, clip);
    }

    /// The convex polygon through `points`, clipped to the current scope. Fewer
    /// than three points or a non-finite one draws nothing.
    fn push_polygon(&mut self, points: &[[f32; 2]], color: [f32; 4], atlas: &FontAtlas) {
        let Some(clip) = self.clip else {
            return;
        };
        if points.len() < 3 || !points.iter().flatten().all(|v| v.is_finite()) {
            return;
        }
        let mut shape = std::mem::take(&mut self.shape);
        shape.clear();
        shape.extend(points.iter().map(|&point| FringeVertex::opaque_at(point)));
        self.emit_polygon(&shape, color, white_texel_uv(atlas), clip);
        self.shape = shape;
    }

    /// A disc (`thickness <= 0`) or a ring `thickness` wide inside the edge,
    /// with a one-pixel fringe fading each edge like the rounded rectangles. A
    /// ring thinner than a pixel is drawn one pixel wide and fainter, as a thin
    /// segment is.
    fn push_circle(
        &mut self,
        center: [f32; 2],
        radius: f32,
        thickness: f32,
        color: [f32; 4],
        atlas: &FontAtlas,
    ) {
        let Some(clip) = self.clip else {
            return;
        };
        if !(center.iter().all(|v| v.is_finite()) && radius.is_finite() && thickness.is_finite())
            || radius <= 0.0
        {
            return;
        }
        let uv = white_texel_uv(atlas);
        let steps = circle_steps(radius);
        let at = |r: f32, i: usize| {
            let angle = std::f32::consts::TAU * i as f32 / steps as f32;
            [center[0] + r * angle.cos(), center[1] + r * angle.sin()]
        };
        let ring = |pass: &mut Self, inner: FringeVertexAt, outer: FringeVertexAt| {
            for i in 0..steps {
                let next = (i + 1) % steps;
                pass.emit_polygon(
                    &[
                        inner.vertex(at(inner.radius, i)),
                        outer.vertex(at(outer.radius, i)),
                        outer.vertex(at(outer.radius, next)),
                        inner.vertex(at(inner.radius, next)),
                    ],
                    color,
                    uv,
                    clip,
                );
            }
        };
        if thickness <= 0.0 || thickness >= radius {
            let core = (radius - FRINGE).max(0.0);
            let mut shape = std::mem::take(&mut self.shape);
            shape.clear();
            shape.extend((0..steps).map(|i| FringeVertex::opaque_at(at(core, i))));
            self.emit_polygon(&shape, color, uv, clip);
            self.shape = shape;
            ring(
                self,
                FringeVertexAt::opaque(core),
                FringeVertexAt::clear(radius + FRINGE),
            );
            return;
        }
        let (inner, outer) = (radius - thickness, radius);
        if thickness < 1.0 {
            // One pixel centred on the ring, fading to both sides.
            let middle = (inner + outer) / 2.0;
            let faint = [color[0], color[1], color[2], color[3] * thickness];
            return self.push_circle_band(center, middle, faint, uv, clip, steps);
        }
        ring(
            self,
            FringeVertexAt::clear(inner - FRINGE),
            FringeVertexAt::opaque(inner + FRINGE),
        );
        if outer - inner > 2.0 * FRINGE {
            ring(
                self,
                FringeVertexAt::opaque(inner + FRINGE),
                FringeVertexAt::opaque(outer - FRINGE),
            );
        }
        ring(
            self,
            FringeVertexAt::opaque(outer - FRINGE),
            FringeVertexAt::clear(outer + FRINGE),
        );
    }

    /// A one-pixel ring of radius `middle`: opaque on the circle, fading over a
    /// pixel on each side.
    fn push_circle_band(
        &mut self,
        center: [f32; 2],
        middle: f32,
        color: [f32; 4],
        uv: [f32; 2],
        clip: Rect,
        steps: usize,
    ) {
        let at = |r: f32, i: usize| {
            let angle = std::f32::consts::TAU * i as f32 / steps as f32;
            [center[0] + r * angle.cos(), center[1] + r * angle.sin()]
        };
        for (from, to) in [
            (
                FringeVertexAt::clear(middle - 1.0),
                FringeVertexAt::opaque(middle),
            ),
            (
                FringeVertexAt::opaque(middle),
                FringeVertexAt::clear(middle + 1.0),
            ),
        ] {
            for i in 0..steps {
                let next = (i + 1) % steps;
                self.emit_polygon(
                    &[
                        from.vertex(at(from.radius, i)),
                        to.vertex(at(to.radius, i)),
                        to.vertex(at(to.radius, next)),
                        from.vertex(at(from.radius, next)),
                    ],
                    color,
                    uv,
                    clip,
                );
            }
        }
    }

    /// Two triangles whose corner colours interpolate `colors` (top, bottom)
    /// at the clipped edges, so a clipped gradient keeps its slope.
    fn push_vertical_gradient(&mut self, rect: Rect, colors: [[f32; 4]; 2], atlas: &FontAtlas) {
        let (Some(full), Some(clip)) = (drawable(rect), self.clip) else {
            return;
        };
        let Some(visible) = full.intersect(clip) else {
            return;
        };
        let at = |y: f32| -> [f32; 4] {
            let t = (y - full.y) / full.height;
            std::array::from_fn(|i| colors[0][i] + (colors[1][i] - colors[0][i]) * t)
        };
        let (top, bottom) = (visible.y, visible.y + visible.height);
        let (left, right) = (visible.x, visible.x + visible.width);
        let (upper, lower) = (at(top), at(bottom));
        let uv = white_texel_uv(atlas);
        self.overlay.push_triangle(
            [[left, top], [right, top], [right, bottom]],
            uv,
            [upper, upper, lower],
        );
        self.overlay.push_triangle(
            [[left, top], [right, bottom], [left, bottom]],
            uv,
            [upper, lower, lower],
        );
    }

    /// Tessellates a rounded rectangle: an opaque fill of the shape inset by
    /// half a pixel, and a one-pixel ring around its edge whose alpha falls
    /// from 1 to 0 (the antialiasing fringe). A pixel-aligned straight edge
    /// therefore stays crisp. Every triangle is clipped to the current scope.
    fn push_rounded_rect(&mut self, rect: Rect, radius: f32, color: [f32; 4], atlas: &FontAtlas) {
        let (Some(rect), Some(clip)) = (drawable(rect), self.clip) else {
            return;
        };
        let shape = RoundedShape::new(rect, radius);
        if shape.radius <= 0.0 {
            self.push_rect(rect, color, atlas);
            return;
        }
        let uv = white_texel_uv(atlas);
        let inset = FRINGE.min(shape.max_radius());
        let centre =
            FringeVertex::opaque_at([rect.x + rect.width / 2.0, rect.y + rect.height / 2.0]);
        let inner = |i| FringeVertex::opaque_at(shape.outline_point(i, -inset));
        let outer = |i| FringeVertex::clear_at(shape.outline_point(i, FRINGE));
        let count = shape.outline_len();
        for index in 0..count {
            let next = (index + 1) % count;
            self.emit_polygon(&[centre, inner(index), inner(next)], color, uv, clip);
            self.emit_polygon(
                &[inner(index), outer(index), outer(next), inner(next)],
                color,
                uv,
                clip,
            );
        }
    }

    /// Tessellates the stroke of a rounded rectangle: a band `width` pixels
    /// thick inwards from the edge, with a one-pixel antialiasing ramp on both
    /// of its sides, so the inside of the shape is left alone. A stroke
    /// thinner than a pixel is drawn one pixel thick, as faint as it is thin.
    fn push_rounded_ring(
        &mut self,
        rect: Rect,
        (radius, width): (f32, f32),
        color: [f32; 4],
        atlas: &FontAtlas,
    ) {
        let (Some(rect), Some(clip)) = (drawable(rect), self.clip) else {
            return;
        };
        if width.is_nan() || width <= 0.0 {
            return;
        }
        let shape = RoundedShape::new(rect, radius);
        let uv = white_texel_uv(atlas);
        let edge = -FRINGE;
        let band = -(width.max(2.0 * FRINGE)) + FRINGE;
        let vertex = |index: usize, offset: f32, opaque: bool| {
            let position = shape.outline_point(index, offset);
            if opaque {
                FringeVertex::opaque_at(position)
            } else {
                FringeVertex::clear_at(position)
            }
        };
        let count = shape.outline_len();
        for index in 0..count {
            let next = (index + 1) % count;
            let rows = [
                (FRINGE, false),
                (edge, true),
                (band, true),
                (band - 2.0 * FRINGE, false),
            ];
            for pair in rows.windows(2) {
                let (from, to) = (pair[0], pair[1]);
                self.emit_polygon(
                    &[
                        vertex(index, from.0, from.1),
                        vertex(index, to.0, to.1),
                        vertex(next, to.0, to.1),
                        vertex(next, from.0, from.1),
                    ],
                    color,
                    uv,
                    clip,
                );
            }
        }
    }

    /// Clips the convex `corners` to `clip` and appends the result as a
    /// triangle fan, scaling the alpha of `color` by each vertex.
    fn emit_polygon(
        &mut self,
        corners: &[FringeVertex],
        color: [f32; 4],
        uv: [f32; 2],
        clip: Rect,
    ) {
        self.polygon.clear();
        self.polygon.extend_from_slice(corners);
        for edge in ClipEdge::around(clip) {
            edge.clip(&self.polygon, &mut self.clipped);
            std::mem::swap(&mut self.polygon, &mut self.clipped);
            if self.polygon.len() < 3 {
                return;
            }
        }
        let tint = |vertex: &FringeVertex| [color[0], color[1], color[2], color[3] * vertex.alpha];
        let first = self.polygon[0];
        for pair in self.polygon[1..].windows(2) {
            self.overlay.push_triangle(
                [first.position, pair[0].position, pair[1].position],
                uv,
                [tint(&first), tint(&pair[0]), tint(&pair[1])],
            );
        }
    }

    fn push_image(&mut self, src: [f32; 4], dst: Rect, color: [f32; 4]) {
        let (Some(visible), Some(clip)) = (drawable(dst), self.clip) else {
            return;
        };
        let Some(visible) = visible.intersect(clip) else {
            return;
        };
        let [u_min, v_min, u_max, v_max] = src;
        let u_span = u_max - u_min;
        let v_span = v_max - v_min;
        let cu0 = u_min + (visible.x - dst.x) / dst.width * u_span;
        let cv0 = v_min + (visible.y - dst.y) / dst.height * v_span;
        let cu1 = u_min + (visible.right() - dst.x) / dst.width * u_span;
        let cv1 = v_min + (visible.bottom() - dst.y) / dst.height * v_span;
        self.overlay.push_quad(
            [visible.x, visible.y, visible.width, visible.height],
            [cu0, cv0],
            [cu1, cv1],
            color,
        );
    }

    fn flush_batch_if_needed(
        &mut self,
        needed: UiBatchKind,
        current: &mut UiBatchKind,
        start: &mut u32,
    ) {
        if *current == needed {
            return;
        }
        let total = self.overlay.vertex_count();
        if total > *start {
            self.batches.push(UiBatch {
                kind: *current,
                first: *start,
                count: total - *start,
            });
        }
        *current = needed;
        *start = total;
    }

    /// Pushes the glyphs of a text run. Font glyphs go to batches of `kind`;
    /// an inline glyph (ADR-0112) switches to its image's batch and back.
    fn push_text(
        &mut self,
        (position, text, style, atlas): ([f32; 2], &str, &TextStyle, &FontAtlas),
        kind: UiBatchKind,
        (current, start): (&mut UiBatchKind, &mut u32),
    ) {
        let (scale, color) = (style.scale, style.color);
        let Some(clip) = self.clip else {
            return;
        };
        if !position[0].is_finite()
            || !position[1].is_finite()
            || !scale.is_finite()
            || scale <= 0.0
        {
            return;
        }
        let line_height = atlas.line_height * scale;
        let text = atlas.substitute(text);
        let inline = atlas.inline_glyphs();
        let mut cursor = position;
        for character in text.chars() {
            if character == '\n' {
                cursor = [position[0], cursor[1] + line_height];
                continue;
            }
            if let Some(found) = inline.locate(character) {
                // No shadow and no turn: the glyph only takes its place.
                if !style.shadow && style.rotation == 0.0 {
                    self.push_inline_glyph(cursor, &found, style, (current, start));
                }
                cursor[0] += found.set.advance * scale;
                continue;
            }
            let Some(glyph) = atlas.glyph_or_fallback(character) else {
                continue;
            };
            self.flush_batch_if_needed(kind, current, start);
            let quad = glyph_quad(cursor, glyph, atlas, scale);
            if style.rotation != 0.0 || style.italic {
                let corners = glyph_corners(quad, style, position);
                self.push_corner_glyph(corners, glyph, color, clip);
                cursor[0] += glyph.pen.trunc() * scale;
                continue;
            }
            if let Some(visible) = drawable(quad).and_then(|quad| quad.intersect(clip)) {
                let (uv_min, uv_max) = clipped_uv(glyph, quad, visible);
                self.overlay.push_quad(
                    [visible.x, visible.y, visible.width, visible.height],
                    uv_min,
                    uv_max,
                    color,
                );
            }
            // `renderStringAtPos`: `posX += (float)((int) f)` of what the
            // glyph drew, which is not what `getCharWidth` measures.
            cursor[0] += glyph.pen.trunc() * scale;
        }
    }

    /// Pushes one inline glyph at the pen position `cursor`, in its image's
    /// batch, untinted and with the text's opacity.
    fn push_inline_glyph(
        &mut self,
        cursor: [f32; 2],
        found: &InlineGlyph<'_>,
        style: &TextStyle,
        (current, start): (&mut UiBatchKind, &mut u32),
    ) {
        let set = found.set;
        let side = set.glyph_size * style.scale;
        let image = set.pick_image(side);
        let (Some(uv), Some(layout)) = (set.uv(image, found.glyph), set.images().get(image)) else {
            return;
        };
        // Half a texel in, so the linear filter never reads the next cell.
        let (half_u, half_v) = (0.5 / layout.width as f32, 0.5 / layout.height as f32);
        let uv = [
            uv[0] + half_u,
            uv[1] + half_v,
            uv[2] - half_u,
            uv[3] - half_v,
        ];
        let dst = Rect::new(
            cursor[0] + set.offset[0] * style.scale,
            cursor[1] + set.offset[1] * style.scale,
            side,
            side,
        );
        let kind = UiBatchKind::Inline {
            set: found.set_index as u8,
            image: image as u8,
        };
        self.flush_batch_if_needed(kind, current, start);
        self.push_image(uv, dst, [1.0, 1.0, 1.0, style.color[3]]);
    }

    /// A glyph of turned or sheared text, given by its four corners. The
    /// clip only culls glyphs whose bounding box is outside it; a glyph that
    /// straddles the clip edge is drawn whole.
    fn push_corner_glyph(
        &mut self,
        corners: [[f32; 2]; 4],
        glyph: &Glyph,
        color: [f32; 4],
        clip: Rect,
    ) {
        let xs = corners.map(|c| c[0]);
        let ys = corners.map(|c| c[1]);
        let low = |v: [f32; 4]| v.into_iter().fold(f32::INFINITY, f32::min);
        let high = |v: [f32; 4]| v.into_iter().fold(f32::NEG_INFINITY, f32::max);
        let bounds = Rect::new(low(xs), low(ys), high(xs) - low(xs), high(ys) - low(ys));
        if bounds.intersect(clip).is_some() {
            self.overlay
                .push_corners(corners, glyph.uv_min, glyph.uv_max, color);
        }
    }

    fn push_clip(&mut self, rect: Rect) {
        let intersection = match (self.clip, drawable(rect)) {
            (Some(current), Some(rect)) => current.intersect(rect),
            _ => None,
        };
        self.clip_stack.push(self.clip);
        self.clip = intersection;
    }

    fn pop_clip(&mut self) {
        if let Some(previous) = self.clip_stack.pop() {
            self.clip = previous;
        }
    }
}

/// Half the width of the antialiasing fringe of a rounded rectangle, in
/// physical pixels: the shape edge is the middle of a one-pixel ramp.
const FRINGE: f32 = 0.5;

/// Corners of a circle: enough that the chord strays less than about a quarter
/// pixel from the arc (`r (1 - cos(pi / n))`), between 12 and 128.
fn circle_steps(radius: f32) -> usize {
    ((radius.max(0.0).sqrt() * 4.5).ceil() as usize).clamp(12, 128)
}

/// One edge of a circle band: its radius and whether the colour is full there.
#[derive(Debug, Clone, Copy)]
struct FringeVertexAt {
    radius: f32,
    opaque: bool,
}

impl FringeVertexAt {
    fn opaque(radius: f32) -> Self {
        Self {
            radius: radius.max(0.0),
            opaque: true,
        }
    }

    fn clear(radius: f32) -> Self {
        Self {
            radius: radius.max(0.0),
            opaque: false,
        }
    }

    fn vertex(self, position: [f32; 2]) -> FringeVertex {
        if self.opaque {
            FringeVertex::opaque_at(position)
        } else {
            FringeVertex::clear_at(position)
        }
    }
}

/// A polygon corner with the share of the shape colour it carries.
#[derive(Debug, Clone, Copy)]
struct FringeVertex {
    position: [f32; 2],
    alpha: f32,
}

impl FringeVertex {
    fn opaque_at(position: [f32; 2]) -> Self {
        Self {
            position,
            alpha: 1.0,
        }
    }

    fn clear_at(position: [f32; 2]) -> Self {
        Self {
            position,
            alpha: 0.0,
        }
    }

    fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            position: [
                self.position[0] + (other.position[0] - self.position[0]) * t,
                self.position[1] + (other.position[1] - self.position[1]) * t,
            ],
            alpha: self.alpha + (other.alpha - self.alpha) * t,
        }
    }
}

/// The outline of a rounded rectangle as a closed polygon: four arcs of
/// `segments + 1` points each, clockwise from the top-right corner.
struct RoundedShape {
    rect: Rect,
    radius: f32,
    segments: usize,
}

impl RoundedShape {
    /// The radius is clamped to half the shorter side; a radius that is
    /// zero, negative or not finite gives a plain rectangle.
    fn new(rect: Rect, radius: f32) -> Self {
        let max_radius = rect.width.min(rect.height) / 2.0;
        let radius = if radius.is_finite() {
            radius.clamp(0.0, max_radius)
        } else {
            0.0
        };
        // Two segments per square root of a pixel of radius keeps the arc
        // error well below a pixel; the cap bounds the vertex count.
        let segments = ((radius.sqrt() * 2.0).ceil() as usize).clamp(2, 16);
        Self {
            rect,
            radius,
            segments,
        }
    }

    /// Half the shorter side: the largest radius the rectangle can have.
    fn max_radius(&self) -> f32 {
        self.rect.width.min(self.rect.height) / 2.0
    }

    /// Number of points of the outline.
    fn outline_len(&self) -> usize {
        4 * (self.segments + 1)
    }

    /// Point `index` of the outline, moved `offset` pixels away from the
    /// shape (negative: inwards). Arcs keep their centres, so the offset
    /// outline is the same shape with a radius changed by `offset`.
    fn outline_point(&self, index: usize, offset: f32) -> [f32; 2] {
        let per_corner = self.segments + 1;
        let (corner, step) = (index / per_corner, index % per_corner);
        let r = self.radius;
        let (left, top) = (self.rect.x, self.rect.y);
        let (right, bottom) = (self.rect.right(), self.rect.bottom());
        let (centre, start) = [
            ([right - r, top + r], -FRAC_PI_2),
            ([right - r, bottom - r], 0.0),
            ([left + r, bottom - r], FRAC_PI_2),
            ([left + r, top + r], PI),
        ][corner];
        let angle = start + FRAC_PI_2 * step as f32 / self.segments as f32;
        let reach = (r + offset).max(0.0);
        [
            centre[0] + reach * angle.cos(),
            centre[1] + reach * angle.sin(),
        ]
    }
}

/// One side of the clip rectangle, as a half-plane for polygon clipping.
#[derive(Clone, Copy)]
struct ClipEdge {
    axis: usize,
    bound: f32,
    keep_above: bool,
}

impl ClipEdge {
    /// The four sides of `clip`.
    fn around(clip: Rect) -> [Self; 4] {
        let side = |axis, bound, keep_above| Self {
            axis,
            bound,
            keep_above,
        };
        [
            side(0, clip.x, true),
            side(0, clip.right(), false),
            side(1, clip.y, true),
            side(1, clip.bottom(), false),
        ]
    }

    fn contains(self, vertex: &FringeVertex) -> bool {
        let value = vertex.position[self.axis];
        if self.keep_above {
            value >= self.bound
        } else {
            value <= self.bound
        }
    }

    /// Sutherland-Hodgman step: the part of the convex `input` inside this
    /// half-plane, written to `output` (cleared first). Alpha is
    /// interpolated along cut edges.
    fn clip(self, input: &[FringeVertex], output: &mut Vec<FringeVertex>) {
        output.clear();
        let Some(&last) = input.last() else {
            return;
        };
        let mut previous = last;
        for &current in input {
            if self.contains(&current) != self.contains(&previous) {
                let (from, to) = (previous.position[self.axis], current.position[self.axis]);
                output.push(previous.lerp(current, (self.bound - from) / (to - from)));
            }
            if self.contains(&current) {
                output.push(current);
            }
            previous = current;
        }
    }
}

/// A rectangle with finite coordinates and a positive area.
fn drawable(rect: Rect) -> Option<Rect> {
    if rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite()
        && rect.width > 0.0
        && rect.height > 0.0
    {
        Some(rect)
    } else {
        None
    }
}

/// Pixel-space quad of one glyph at `scale`, with its top-left at `cursor`.
fn glyph_quad(cursor: [f32; 2], glyph: &Glyph, atlas: &FontAtlas, scale: f32) -> Rect {
    Rect::new(
        cursor[0],
        cursor[1],
        (glyph.uv_max[0] - glyph.uv_min[0]) * atlas.width as f32 * scale * glyph.scale,
        (glyph.uv_max[1] - glyph.uv_min[1]) * atlas.height as f32 * scale * glyph.scale,
    )
}

/// The corners of a glyph `quad` (top-left first, clockwise) after the
/// italic shear and the turn of `style` around `origin`.
///
/// Source: `FontRenderer.renderChar` moves the top corners one unit right and
/// the bottom corners one unit left for an italic glyph.
fn glyph_corners(quad: Rect, style: &TextStyle, origin: [f32; 2]) -> [[f32; 2]; 4] {
    let shear = if style.italic { style.scale } else { 0.0 };
    let (sin, cos) = style.rotation.sin_cos();
    [
        [quad.x + shear, quad.y],
        [quad.right() + shear, quad.y],
        [quad.right() - shear, quad.bottom()],
        [quad.x - shear, quad.bottom()],
    ]
    .map(|[x, y]| {
        let (dx, dy) = (x - origin[0], y - origin[1]);
        [
            origin[0] + dx * cos - dy * sin,
            origin[1] + dx * sin + dy * cos,
        ]
    })
}

/// The part of `glyph`'s UV rectangle that corresponds to `visible`.
fn clipped_uv(glyph: &Glyph, quad: Rect, visible: Rect) -> ([f32; 2], [f32; 2]) {
    let u_span = glyph.uv_max[0] - glyph.uv_min[0];
    let v_span = glyph.uv_max[1] - glyph.uv_min[1];
    let u0 = glyph.uv_min[0] + (visible.x - quad.x) / quad.width * u_span;
    let u1 = glyph.uv_min[0] + (visible.right() - quad.x) / quad.width * u_span;
    let v0 = glyph.uv_min[1] + (visible.y - quad.y) / quad.height * v_span;
    let v1 = glyph.uv_min[1] + (visible.bottom() - quad.y) / quad.height * v_span;
    ([u0, v0], [u1, v1])
}

/// Centre of the white texel of `atlas`, used for solid rectangles.
fn white_texel_uv(atlas: &FontAtlas) -> [f32; 2] {
    let [u_min, v_min, u_max, v_max] = atlas.white_uv;
    let u = (u_min + u_max) * 0.5;
    let v = (v_min + v_max) * 0.5;
    if u.is_finite() && v.is_finite() {
        [u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)]
    } else {
        [0.0, 0.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use umicraft_ui::{Glyph, TextStyle};

    const COLOR: [f32; 4] = [0.2, 0.4, 0.6, 0.8];

    #[test]
    fn a_quarter_turn_swaps_the_axes_of_a_quad() {
        let quad = umicraft_ui::Rect::new(10.0, 10.0, 8.0, 4.0);
        let style = TextStyle::new(1.0, COLOR).rotated(std::f32::consts::FRAC_PI_2);
        let corners = glyph_corners(quad, &style, [10.0, 10.0]);
        // The top-right corner (+8, 0) goes to (0, +8): text turned
        // clockwise on a y-down screen runs downwards.
        assert!((corners[1][0] - 10.0).abs() < 1e-4 && (corners[1][1] - 18.0).abs() < 1e-4);
        assert!((corners[3][0] - 6.0).abs() < 1e-4 && (corners[3][1] - 10.0).abs() < 1e-4);
    }

    /// `FontRenderer.renderChar`: an italic glyph leans right, the top edge
    /// one unit right and the bottom edge one unit left of an upright one.
    #[test]
    fn an_italic_glyph_leans_one_unit_each_way() {
        let quad = umicraft_ui::Rect::new(10.0, 10.0, 8.0, 8.0);
        let style = TextStyle::new(2.0, COLOR).with_italic(true);
        let corners = glyph_corners(quad, &style, [10.0, 10.0]);
        assert_eq!(corners[0], [12.0, 10.0]);
        assert_eq!(corners[1], [20.0, 10.0]);
        assert_eq!(corners[2], [16.0, 18.0]);
        assert_eq!(corners[3], [8.0, 18.0]);
    }

    #[test]
    fn italic_text_is_drawn_and_wider_than_upright_text() {
        let span = |italic: bool| {
            let mut list = DrawList::new();
            let style = TextStyle::new(2.0, COLOR).with_italic(italic);
            list.text([10.0, 40.0], "IIII", style);
            let mut pass = UiPass::new(128, 128);
            pass.rebuild(&list, &atlas());
            let xs: Vec<f32> = pass
                .overlay
                .vertices()
                .iter()
                .map(|v| v.position[0])
                .collect();
            let low = xs.iter().copied().fold(f32::INFINITY, f32::min);
            let high = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            high - low
        };
        assert!(span(true) > span(false));
    }

    #[test]
    fn turned_text_covers_a_taller_box_than_upright_text() {
        let height = |rotation: f32| {
            let mut list = DrawList::new();
            let style = TextStyle::new(2.0, COLOR).rotated(rotation);
            list.text([10.0, 40.0], "WWWWWWWW", style);
            let mut pass = UiPass::new(128, 128);
            pass.rebuild(&list, &atlas());
            let ys: Vec<f32> = pass
                .overlay
                .vertices()
                .iter()
                .map(|v| v.position[1])
                .collect();
            let low = ys.iter().copied().fold(f32::INFINITY, f32::min);
            let high = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            high - low
        };
        assert!(height(-20f32.to_radians()) > height(0.0) * 1.5);
    }

    #[test]
    fn an_inverted_image_gets_its_own_batch() {
        let mut list = DrawList::new();
        let dst = umicraft_ui::Rect::new(0.0, 0.0, 16.0, 16.0);
        list.image([0.0, 0.0, 0.5, 0.5], dst, [1.0; 4]);
        list.image_inverted([0.0, 0.0, 0.5, 0.5], dst);
        list.image_inverted([0.0, 0.0, 0.5, 0.5], dst);
        let mut pass = UiPass::new(64, 64);
        pass.rebuild(&list, &atlas());
        let kinds: Vec<_> = pass.batches().iter().map(|b| (b.kind, b.count)).collect();
        assert_eq!(
            kinds,
            [(UiBatchKind::Gui, 6), (UiBatchKind::GuiInverted, 12)]
        );
    }

    fn atlas() -> FontAtlas {
        FontAtlas::new(
            16,
            8,
            vec![0; 16 * 8],
            vec![
                Glyph {
                    character: 'A',
                    uv_min: [0.0, 0.0],
                    uv_max: [0.5, 1.0],
                    advance: 4.0,
                    pen: 4.0,
                    scale: 1.0,
                },
                Glyph {
                    character: 'B',
                    uv_min: [0.5, 0.0],
                    uv_max: [1.0, 1.0],
                    advance: 6.0,
                    pen: 6.0,
                    scale: 1.0,
                },
            ],
            10.0,
            [0.75, 0.5, 1.0, 1.0],
        )
    }

    fn assert_close(actual: [f32; 2], expected: [f32; 2]) {
        assert!(
            (actual[0] - expected[0]).abs() < 1e-5 && (actual[1] - expected[1]).abs() < 1e-5,
            "expected {expected:?}, got {actual:?}"
        );
    }

    #[test]
    fn a_texture_command_gets_its_own_batch_per_key() {
        let font = FontAtlas::fallback();
        let mut list = DrawList::new();
        let dst = Rect::new(10.0, 10.0, 8.0, 8.0);
        list.rect(dst, [0.0, 0.0, 0.0, 0.5]);
        list.texture(7, [0.0, 0.0, 0.5, 1.0], dst, [1.0, 0.0, 0.0, 1.0]);
        list.texture(7, [0.5, 0.0, 1.0, 1.0], dst, [1.0; 4]);
        list.texture(8, [0.0, 0.0, 1.0, 1.0], dst, [1.0; 4]);
        let mut pass = UiPass::new(200, 100);
        pass.rebuild(&list, &font);
        let kinds: Vec<(UiBatchKind, u32)> = pass
            .batches()
            .iter()
            .map(|batch| (batch.kind, batch.count))
            .collect();
        assert_eq!(
            kinds,
            [
                (UiBatchKind::Font, 6),
                (UiBatchKind::Texture { key: 7 }, 12),
                (UiBatchKind::Texture { key: 8 }, 6),
            ]
        );
        let first = &pass.vertices()[pass.batches()[1].first as usize];
        assert_eq!(first.color, [1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn inline_glyphs_switch_to_their_image_and_skip_the_shadow() {
        use umicraft_ui::{InlineGlyphs, InlineImage, InlineSet};

        let font = FontAtlas::fallback();
        let image = |side| InlineImage {
            width: side * 2,
            height: side,
            cell: side,
            glyph: side,
        };
        font.set_inline_glyphs(InlineGlyphs::new(vec![InlineSet::new(
            '\u{EEEE}',
            vec![image(16), image(32)],
            [("😀", 1)],
            (8.0, 9.0, [0.0, -1.0]),
        )]));
        let mut list = DrawList::new();
        let text = "a\u{EEEE}😀a";
        list.text(
            [10.0, 10.0],
            text,
            TextStyle::new(2.0, [1.0, 0.0, 0.0, 0.5]).with_shadow(true),
        );
        list.text(
            [10.0, 10.0],
            text,
            TextStyle::new(2.0, [1.0, 0.0, 0.0, 0.5]),
        );
        let mut pass = UiPass::new(200, 100);
        pass.rebuild(&list, &font);
        let kinds: Vec<(UiBatchKind, u32)> = pass
            .batches()
            .iter()
            .map(|batch| (batch.kind, batch.count))
            .collect();
        // The shadow's two letters, then the text: a letter, the glyph from
        // the 16 pixel image (16 pixels on screen at scale 2), a letter.
        assert_eq!(
            kinds,
            [
                (UiBatchKind::Font, 18),
                (UiBatchKind::Inline { set: 0, image: 0 }, 6),
                (UiBatchKind::Font, 6),
            ]
        );
        let glyph = &pass.vertices()[pass.batches()[1].first as usize..][..6];
        // Untinted, with the text's opacity.
        assert!(glyph.iter().all(|v| v.color == [1.0, 1.0, 1.0, 0.5]));
        // Cell 1 of a two-cell image, half a texel in.
        let u: Vec<f32> = glyph.iter().map(|v| v.uv[0]).collect();
        let (low, high) = (0.5 + 0.5 / 32.0, 1.0 - 0.5 / 32.0);
        assert!(u
            .iter()
            .all(|&u| (u - low).abs() < 1e-5 || (u - high).abs() < 1e-5));
    }

    #[test]
    fn items_draw_from_the_icon_atlas_in_command_order() {
        let mut list = DrawList::new();
        list.rect(Rect::new(0.0, 0.0, 16.0, 16.0), [1.0; 4]);
        list.item(7, Rect::new(0.0, 0.0, 16.0, 16.0), false);
        list.item(8, Rect::new(16.0, 0.0, 16.0, 16.0), false);
        let mut pass = UiPass::new(64, 64);
        pass.rebuild_with_icons(&list, &atlas(), &|key| {
            (key == 7).then_some([0.0, 0.0, 0.5, 0.5])
        });
        let kinds: Vec<UiBatchKind> = pass.batches().iter().map(|batch| batch.kind).collect();
        assert_eq!(kinds, [UiBatchKind::Font, UiBatchKind::Icon]);
        // Key 8 has no rendered icon yet and draws nothing.
        assert_eq!(pass.batches()[1].count, 6);
    }

    #[test]
    fn a_glint_item_emits_an_icon_batch_then_a_glint_batch_over_the_same_quad() {
        let mut list = DrawList::new();
        list.item(7, Rect::new(0.0, 0.0, 16.0, 16.0), true);
        list.item(7, Rect::new(16.0, 0.0, 16.0, 16.0), false);
        let uv = [0.0, 0.25, 0.5, 0.75];
        let mut pass = UiPass::new(64, 64);
        pass.rebuild_with_icons(&list, &atlas(), &|_| Some(uv));
        let batches: Vec<(UiBatchKind, u32)> = pass
            .batches()
            .iter()
            .map(|batch| (batch.kind, batch.count))
            .collect();
        assert_eq!(
            batches,
            [
                (UiBatchKind::Icon, 6),
                (UiBatchKind::IconGlint, 6),
                (UiBatchKind::Icon, 6)
            ]
        );
        // The glint quad repeats the icon quad and carries the atlas rect.
        let vertices = pass.vertices();
        assert_eq!(vertices[0].position, vertices[6].position);
        assert_eq!(vertices[6].color, uv);
    }

    #[test]
    fn a_segment_is_a_band_of_its_thickness_around_the_line() {
        let mut list = DrawList::new();
        list.segment([10.0, 50.0], [90.0, 50.0], 4.0, COLOR);
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());

        assert_eq!(pass.vertex_count(), 6, "one quad");
        for vertex in pass.vertices() {
            let [x, y] = vertex.position;
            assert!((-0.8 - 1e-5..=0.8 + 1e-5).contains(&x), "{x}");
            assert!((y.abs() - 0.04).abs() < 1e-5, "{y}");
            assert_eq!(vertex.color, COLOR);
        }
    }

    #[test]
    fn a_segment_thinner_than_a_pixel_is_one_pixel_and_fainter() {
        let mut list = DrawList::new();
        list.segment([10.0, 50.0], [90.0, 50.0], 0.25, COLOR);
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());
        assert_eq!(pass.vertex_count(), 6);
        for vertex in pass.vertices() {
            // Half a pixel either side of y = 50 is 0.01 in clip space.
            assert!((vertex.position[1].abs() - 0.01).abs() < 1e-5);
            assert!((vertex.color[3] - COLOR[3] * 0.25).abs() < 1e-6);
        }
    }

    /// The pixel position of a clip-space vertex of a 100x100 pass.
    fn pixel(position: [f32; 2]) -> [f32; 2] {
        [(position[0] + 1.0) * 50.0, (1.0 - position[1]) * 50.0]
    }

    #[test]
    fn a_disc_stays_within_its_radius_and_fades_at_the_edge() {
        let mut list = DrawList::new();
        list.circle([50.0, 50.0], 20.0, 0.0, COLOR);
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());
        assert!(pass.vertex_count() > 0);
        let mut edge = 0;
        for vertex in pass.vertices() {
            let [x, y] = pixel(vertex.position);
            let r = (x - 50.0).hypot(y - 50.0);
            assert!(r <= 20.5 + 1e-3, "{r}");
            if r > 20.25 {
                edge += 1;
                assert_eq!(vertex.color[3], 0.0, "the outer fringe is clear");
            }
        }
        assert!(edge > 0, "an outer fringe");
    }

    #[test]
    fn a_ring_leaves_its_middle_empty() {
        let mut list = DrawList::new();
        list.circle([50.0, 50.0], 20.0, 4.0, COLOR);
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());
        for vertex in pass.vertices() {
            let [x, y] = pixel(vertex.position);
            let r = (x - 50.0).hypot(y - 50.0);
            assert!((15.5 - 1e-3..=20.5 + 1e-3).contains(&r), "{r}");
        }
        let mut thin = DrawList::new();
        thin.circle([50.0, 50.0], 20.0, 0.5, COLOR);
        pass.rebuild(&thin, &atlas());
        assert!(pass
            .vertices()
            .iter()
            .all(|vertex| vertex.color[3] <= COLOR[3] * 0.5 + 1e-6));
    }

    #[test]
    fn a_polygon_is_a_fan_cut_to_the_clip() {
        let mut list = DrawList::new();
        list.polygon(
            vec![[10.0, 10.0], [60.0, 10.0], [60.0, 60.0], [10.0, 60.0]],
            COLOR,
        );
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());
        assert_eq!(pass.vertex_count(), 6, "two triangles");
        let mut clipped = DrawList::new();
        clipped.push_clip(Rect::new(0.0, 0.0, 30.0, 30.0));
        clipped.polygon(vec![[10.0, 10.0], [60.0, 10.0], [10.0, 60.0]], COLOR);
        clipped.pop_clip();
        pass.rebuild(&clipped, &atlas());
        assert!(pass.vertex_count() > 0);
        for vertex in pass.vertices() {
            let [x, y] = pixel(vertex.position);
            assert!(x <= 30.0 + 1e-3 && y <= 30.0 + 1e-3);
        }
        let mut degenerate = DrawList::new();
        degenerate.polygon(vec![[0.0, 0.0], [1.0, 1.0]], COLOR);
        pass.rebuild(&degenerate, &atlas());
        assert_eq!(pass.vertex_count(), 0);
    }

    #[test]
    fn a_degenerate_or_non_finite_segment_draws_nothing() {
        let mut list = DrawList::new();
        list.segment([5.0, 5.0], [5.0, 5.0], 2.0, COLOR);
        list.segment([0.0, 0.0], [f32::NAN, 1.0], 2.0, COLOR);
        list.segment([0.0, 0.0], [10.0, 1.0], f32::INFINITY, COLOR);
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());
        assert_eq!(pass.vertex_count(), 0);
    }

    #[test]
    fn rectangles_use_the_white_texel_and_the_requested_quad() {
        let mut list = DrawList::new();
        list.rect(Rect::new(10.0, 20.0, 30.0, 40.0), COLOR);
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());

        assert_eq!(pass.vertex_count(), 6);
        assert_close(pass.vertices()[0].position, [-0.8, 0.6]);
        assert_close(pass.vertices()[2].position, [-0.2, -0.2]);
        assert_close(pass.vertices()[5].position, [-0.8, -0.2]);
        for vertex in pass.vertices() {
            assert_eq!(vertex.uv, [0.875, 0.75]);
            assert_eq!(vertex.color, COLOR);
        }
    }

    #[test]
    fn text_uses_the_glyph_uv_and_advances_by_its_metric() {
        let mut list = DrawList::new();
        list.text([2.0, 4.0], "AB", TextStyle::new(1.0, COLOR));
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());

        assert_eq!(pass.vertex_count(), 12);
        // A: 8×8 quad at (2, 4); B: advance 4, so at (6, 4).
        assert_close(pass.vertices()[1].position, ndc(10.0, 4.0));
        assert_eq!(pass.vertices()[0].uv, [0.0, 0.0]);
        assert_eq!(pass.vertices()[2].uv, [0.5, 1.0]);
        assert_close(pass.vertices()[6].position, ndc(6.0, 4.0));
        assert_eq!(pass.vertices()[6].uv, [0.5, 0.0]);
        assert_eq!(pass.vertices()[8].uv, [1.0, 1.0]);
    }

    #[test]
    fn newline_returns_to_the_run_start_and_moves_one_line() {
        let mut list = DrawList::new();
        list.text([2.0, 4.0], "A\nB", TextStyle::new(1.0, COLOR));
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());

        assert_close(pass.vertices()[6].position, ndc(2.0, 14.0));
    }

    #[test]
    fn nested_clips_intersect_and_pop_restores_the_parent() {
        let mut list = DrawList::new();
        list.push_clip(Rect::new(0.0, 0.0, 50.0, 50.0));
        list.push_clip(Rect::new(25.0, 25.0, 50.0, 50.0));
        list.rect(Rect::new(0.0, 0.0, 100.0, 100.0), COLOR);
        list.pop_clip();
        list.rect(Rect::new(0.0, 0.0, 100.0, 100.0), COLOR);
        list.pop_clip();
        list.rect(Rect::new(0.0, 0.0, 100.0, 100.0), COLOR);

        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());

        assert_eq!(pass.vertex_count(), 18);
        assert_close(pass.vertices()[0].position, [-0.5, 0.5]);
        assert_close(pass.vertices()[2].position, [0.0, 0.0]);
        assert_close(pass.vertices()[6].position, [-1.0, 1.0]);
        assert_close(pass.vertices()[8].position, [0.0, 0.0]);
        assert_close(pass.vertices()[12].position, [-1.0, 1.0]);
        assert_close(pass.vertices()[14].position, [1.0, -1.0]);
    }

    #[test]
    fn an_empty_intersection_suppresses_commands_until_the_scope_is_popped() {
        let mut list = DrawList::new();
        list.push_clip(Rect::new(0.0, 0.0, 10.0, 10.0));
        list.push_clip(Rect::new(20.0, 20.0, 10.0, 10.0));
        list.rect(Rect::new(0.0, 0.0, 100.0, 100.0), COLOR);
        list.text([0.0, 0.0], "A", TextStyle::new(1.0, COLOR));
        list.pop_clip();
        list.rect(Rect::new(0.0, 0.0, 10.0, 10.0), COLOR);

        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());

        assert_eq!(pass.vertex_count(), 6);
        assert_close(pass.vertices()[0].position, [-1.0, 1.0]);
        assert_close(pass.vertices()[2].position, [-0.8, 0.8]);
    }

    #[test]
    fn commands_are_emitted_in_list_order() {
        let mut list = DrawList::new();
        list.push_clip(Rect::new(0.0, 0.0, 50.0, 50.0));
        list.rect(Rect::new(10.0, 10.0, 10.0, 10.0), COLOR);
        list.text([2.0, 2.0], "A", TextStyle::new(1.0, COLOR));
        list.pop_clip();
        list.rect(Rect::new(60.0, 60.0, 10.0, 10.0), COLOR);

        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());

        assert_eq!(pass.vertex_count(), 18);
        assert_close(pass.vertices()[0].position, ndc(10.0, 10.0));
        assert_close(pass.vertices()[6].position, ndc(2.0, 2.0));
        assert_eq!(pass.vertices()[6].uv, [0.0, 0.0]);
        assert_close(pass.vertices()[12].position, ndc(60.0, 60.0));
    }

    #[test]
    fn a_partially_clipped_glyph_maps_its_uv_proportionally() {
        let mut list = DrawList::new();
        list.push_clip(Rect::new(2.0, 0.0, 4.0, 8.0));
        list.text([0.0, 0.0], "A", TextStyle::new(1.0, COLOR));

        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());

        assert_eq!(pass.vertex_count(), 6);
        assert_close(pass.vertices()[0].position, ndc(2.0, 0.0));
        assert_close(pass.vertices()[2].position, ndc(6.0, 8.0));
        assert_close(pass.vertices()[0].uv, [0.125, 0.0]);
        assert_close(pass.vertices()[1].uv, [0.375, 0.0]);
        assert_close(pass.vertices()[2].uv, [0.375, 1.0]);
        assert_close(pass.vertices()[5].uv, [0.125, 1.0]);
    }

    #[test]
    fn an_unmatched_pop_keeps_the_current_clip() {
        let mut list = DrawList::new();
        list.pop_clip();
        list.rect(Rect::new(0.0, 0.0, 10.0, 10.0), COLOR);

        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());

        assert_eq!(pass.vertex_count(), 6);
    }

    #[test]
    fn resize_reprojects_and_resets_the_clip() {
        let mut list = DrawList::new();
        list.rect(Rect::new(0.0, 0.0, 50.0, 50.0), COLOR);
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());
        assert_close(pass.vertices()[2].position, [0.0, 0.0]);

        pass.resize(200, 200);
        assert!(pass.is_empty(), "resize must drop stale vertices");
        pass.rebuild(&list, &atlas());
        assert_close(pass.vertices()[2].position, [-0.5, 0.5]);
    }

    #[test]
    fn the_fallback_atlas_reproduces_the_overlay_font_metrics() {
        let atlas = fallback_atlas();
        assert_eq!(atlas.width, font::ATLAS_WIDTH);
        assert_eq!(atlas.height, font::ATLAS_HEIGHT);
        assert_eq!(
            atlas.pixels.len(),
            (font::ATLAS_WIDTH * font::ATLAS_HEIGHT) as usize
        );
        assert_eq!(atlas.line_height, (font::CELL_HEIGHT + 2) as f32);

        let upper = atlas.glyph('A').expect("fallback has A");
        let lower = atlas.glyph('a').expect("fallback maps lowercase");
        assert_eq!(upper.uv_min, lower.uv_min);
        assert_eq!(upper.uv_max, lower.uv_max);
        assert_eq!(upper.advance, font::CELL_WIDTH as f32);
        assert_eq!(atlas.glyph(' ').expect("fallback has space").advance, 4.0);

        let (white_min, white_max) = font::cell_uv(font::WHITE_SLOT);
        assert_eq!(
            atlas.white_uv,
            [white_min[0], white_min[1], white_max[0], white_max[1]]
        );
    }

    #[test]
    fn validation_rejects_a_wrong_pixel_count() {
        let mut atlas = atlas();
        atlas.pixels.pop();
        assert_eq!(
            validate_font_atlas(&atlas, 8192),
            Err(FontAtlasError::PixelCount {
                width: 16,
                height: 8,
                expected: 128,
                actual: 127,
            })
        );
    }

    #[test]
    fn validation_rejects_empty_and_out_of_range_atlases() {
        let mut empty = atlas();
        empty.width = 0;
        assert_eq!(
            validate_font_atlas(&empty, 8192),
            Err(FontAtlasError::EmptySize)
        );

        let mut huge = atlas();
        huge.width = 9000;
        huge.pixels = vec![0; 9000 * 8];
        assert_eq!(
            validate_font_atlas(&huge, 8192),
            Err(FontAtlasError::TooLarge {
                width: 9000,
                height: 8,
                max: 8192,
            })
        );

        let mut bad_white = atlas();
        bad_white.white_uv = [0.5, 0.5, 0.4, 1.0];
        assert_eq!(
            validate_font_atlas(&bad_white, 8192),
            Err(FontAtlasError::InvalidWhiteUv([0.5, 0.5, 0.4, 1.0]))
        );
    }

    /// A 32×16 atlas whose 'A' is 16×16 texels, unlike the game test atlas
    /// where it is 8 wide, so the face that drew a glyph shows in its quad.
    fn brand_atlas() -> FontAtlas {
        FontAtlas::new(
            32,
            16,
            vec![0; 32 * 16],
            vec![Glyph {
                character: 'A',
                uv_min: [0.0, 0.0],
                uv_max: [0.5, 1.0],
                advance: 16.0,
                pen: 16.0,
                scale: 1.0,
            }],
            20.0,
            [0.9, 0.9, 1.0, 1.0],
        )
    }

    fn brand_style() -> TextStyle {
        TextStyle::new(1.0, COLOR).with_face(umicraft_ui::FontFace::Brand)
    }

    /// Pixel-space bounds `[min_x, min_y, max_x, max_y]` of the vertices of a
    /// 100×100 pass.
    fn pixel_bounds(pass: &UiPass) -> [f32; 4] {
        let mut bounds = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for vertex in pass.vertices() {
            let x = (vertex.position[0] + 1.0) * 50.0;
            let y = (1.0 - vertex.position[1]) * 50.0;
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
        }
        bounds
    }

    fn rounded_pass(rect: Rect, radius: f32, clip: Option<Rect>) -> UiPass {
        let mut list = DrawList::new();
        if let Some(clip) = clip {
            list.push_clip(clip);
        }
        list.rounded_rect(rect, radius, COLOR);
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());
        pass
    }

    #[test]
    fn brand_text_is_batched_apart_and_uses_the_brand_metrics() {
        let mut list = DrawList::new();
        list.text([0.0, 0.0], "A", TextStyle::new(1.0, COLOR));
        list.text([0.0, 20.0], "A", brand_style());
        list.rect(Rect::new(0.0, 40.0, 4.0, 4.0), COLOR);
        let mut pass = UiPass::new(100, 100);
        pass.set_brand_atlas(Some(brand_atlas()));
        pass.rebuild(&list, &atlas());

        let kinds: Vec<_> = pass.batches().iter().map(|b| (b.kind, b.count)).collect();
        assert_eq!(
            kinds,
            [
                (UiBatchKind::Font, 6),
                (UiBatchKind::BrandFont, 6),
                (UiBatchKind::Font, 6)
            ]
        );
        let width =
            |vertices: &[OverlayVertex]| (vertices[1].position[0] - vertices[0].position[0]) * 50.0;
        assert!((width(&pass.vertices()[0..6]) - 8.0).abs() < 1e-3);
        assert!((width(&pass.vertices()[6..12]) - 16.0).abs() < 1e-3);
    }

    #[test]
    fn brand_text_falls_back_to_the_game_font_without_a_brand_atlas() {
        let mut list = DrawList::new();
        list.text([0.0, 0.0], "A", brand_style());
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());
        let kinds: Vec<_> = pass.batches().iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [UiBatchKind::Font]);
        let width = (pass.vertices()[1].position[0] - pass.vertices()[0].position[0]) * 50.0;
        assert!((width - 8.0).abs() < 1e-3);
    }

    #[test]
    fn the_brand_atlas_survives_rebuilds_and_can_be_removed() {
        let mut list = DrawList::new();
        list.text([0.0, 0.0], "A", brand_style());
        let mut pass = UiPass::new(100, 100);
        pass.set_brand_atlas(Some(brand_atlas()));
        for _ in 0..2 {
            pass.rebuild(&list, &atlas());
            assert_eq!(pass.batches()[0].kind, UiBatchKind::BrandFont);
        }
        pass.set_brand_atlas(None);
        pass.rebuild(&list, &atlas());
        assert_eq!(pass.batches()[0].kind, UiBatchKind::Font);
    }

    #[test]
    fn turned_and_clipped_brand_text_keep_working() {
        let mut pass = UiPass::new(100, 100);
        pass.set_brand_atlas(Some(brand_atlas()));

        let mut list = DrawList::new();
        list.text([20.0, 20.0], "A", brand_style().rotated(0.5));
        pass.rebuild(&list, &atlas());
        assert_eq!(pass.batches()[0].kind, UiBatchKind::BrandFont);
        assert_eq!(pass.vertex_count(), 6);

        let mut list = DrawList::new();
        list.push_clip(Rect::new(0.0, 0.0, 10.0, 10.0));
        list.text([50.0, 50.0], "A", brand_style());
        list.text([50.0, 50.0], "A", brand_style().rotated(0.5));
        pass.rebuild(&list, &atlas());
        assert!(pass.is_empty());

        let mut list = DrawList::new();
        list.push_clip(Rect::new(0.0, 0.0, 8.0, 100.0));
        list.text([0.0, 0.0], "A", brand_style());
        pass.rebuild(&list, &atlas());
        let [_, _, right, _] = pixel_bounds(&pass);
        assert!((right - 8.0).abs() < 1e-3);
        // Half of the 16-texel glyph is visible: the UV is cut in half.
        assert!((pass.vertices()[1].uv[0] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn a_rounded_rect_is_a_fan_and_a_ring_of_triangles() {
        // radius 4 -> 4 segments per corner -> 20 outline points, each with
        // one fill triangle and one two-triangle ring quad.
        let pass = rounded_pass(Rect::new(10.0, 10.0, 40.0, 30.0), 4.0, None);
        assert_eq!(pass.vertex_count(), 20 * 9);
        assert_eq!(
            pass.batches(),
            [UiBatch {
                kind: UiBatchKind::Font,
                first: 0,
                count: 180
            }]
        );
    }

    /// Regression: the border of a card was drawn as clipped strips, which left
    /// the corners without an arc. The ring follows the rounded outline all the
    /// way round and leaves the inside alone.
    #[test]
    fn a_rounded_ring_follows_the_corners_and_leaves_the_inside_empty() {
        let mut list = DrawList::new();
        list.rounded_ring(Rect::new(10.0, 10.0, 40.0, 30.0), 4.0, 1.0, COLOR);
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());
        // 20 outline points, three bands of two triangles each.
        assert_eq!(pass.vertex_count(), 20 * 3 * 6);
        // Signed distance to the rounded rectangle: every vertex is within the
        // stroke and its ramps, none deeper inside.
        let sdf = |[x, y]: [f32; 2]| {
            let (cx, cy) = (30.0, 25.0);
            let (qx, qy) = ((x - cx).abs() - (20.0 - 4.0), (y - cy).abs() - (15.0 - 4.0));
            qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - 4.0
        };
        for vertex in pass.vertices() {
            let distance = sdf(pixel(vertex.position));
            assert!((-1.6..=0.6).contains(&distance), "{distance}");
        }
        // The arc of the top-left corner is there: a vertex on it, off both
        // straight edges.
        let on_arc = pass
            .vertices()
            .iter()
            .map(|vertex| pixel(vertex.position))
            .any(|[x, y]| {
                x > 10.5 && x < 13.0 && y > 10.5 && y < 13.0 && (x - 14.0).hypot(y - 14.0) > 3.0
            });
        assert!(on_arc, "the corner has its arc");
    }

    #[test]
    fn a_ring_without_width_draws_nothing() {
        let mut list = DrawList::new();
        list.rounded_ring(Rect::new(10.0, 10.0, 40.0, 30.0), 4.0, 0.0, COLOR);
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());
        assert_eq!(pass.vertex_count(), 0);
    }

    #[test]
    fn a_rounded_rect_without_radius_is_a_plain_rect() {
        for radius in [0.0, -3.0, f32::NAN] {
            let pass = rounded_pass(Rect::new(10.0, 10.0, 40.0, 30.0), radius, None);
            assert_eq!(pass.vertex_count(), 6);
        }
    }

    #[test]
    fn a_rounded_rect_fades_to_transparent_on_a_one_pixel_fringe() {
        let rect = Rect::new(10.0, 10.0, 40.0, 30.0);
        let pass = rounded_pass(rect, 6.0, None);
        let alphas: Vec<f32> = pass.vertices().iter().map(|v| v.color[3]).collect();
        assert!(alphas
            .iter()
            .all(|a| *a == 0.0 || (*a - COLOR[3]).abs() < 1e-6));
        assert!(alphas.contains(&0.0) && alphas.contains(&COLOR[3]));
        // The ramp is centred on the edge: half a pixel out, half a pixel in.
        let [x0, y0, x1, y1] = pixel_bounds(&pass);
        assert!((x0 - 9.5).abs() < 1e-3 && (y0 - 9.5).abs() < 1e-3);
        assert!((x1 - 50.5).abs() < 1e-3 && (y1 - 40.5).abs() < 1e-3);
        // The colour is the shape colour, sampled from the white texel.
        assert!(pass.vertices().iter().all(|v| v.color[..3] == COLOR[..3]));
        assert!(pass.vertices().iter().all(|v| v.uv == [0.875, 0.75]));
    }

    #[test]
    fn a_too_large_radius_is_clamped_to_half_the_shorter_side() {
        let rect = Rect::new(10.0, 10.0, 40.0, 20.0);
        let huge = rounded_pass(rect, 1000.0, None);
        let half = rounded_pass(rect, 10.0, None);
        assert_eq!(huge.vertices(), half.vertices());
        // A pill's ends are semicircles: its left tip reaches the rect edge.
        let [x0, ..] = pixel_bounds(&huge);
        assert!((x0 - 9.5).abs() < 1e-3);
    }

    #[test]
    fn a_rounded_rect_is_clipped_with_its_fringe_interpolated() {
        let clip = Rect::new(20.0, 15.0, 10.0, 10.0);
        let pass = rounded_pass(Rect::new(10.0, 10.0, 40.0, 30.0), 6.0, Some(clip));
        assert!(!pass.is_empty());
        let [x0, y0, x1, y1] = pixel_bounds(&pass);
        assert!(x0 >= 20.0 - 1e-3 && y0 >= 15.0 - 1e-3);
        assert!(x1 <= 30.0 + 1e-3 && y1 <= 25.0 + 1e-3);
        // The clip lies inside the shape, away from its fringe: all opaque.
        assert!(pass
            .vertices()
            .iter()
            .all(|v| (v.color[3] - COLOR[3]).abs() < 1e-6));
    }

    #[test]
    fn a_rounded_rect_outside_the_clip_or_degenerate_draws_nothing() {
        let clip = Rect::new(80.0, 80.0, 10.0, 10.0);
        assert!(rounded_pass(Rect::new(10.0, 10.0, 40.0, 30.0), 6.0, Some(clip)).is_empty());
        assert!(rounded_pass(Rect::new(10.0, 10.0, 0.0, 30.0), 6.0, None).is_empty());
    }

    #[test]
    fn a_tiny_rounded_rect_keeps_a_valid_fringe() {
        let pass = rounded_pass(Rect::new(10.0, 10.0, 0.4, 0.4), 6.0, None);
        assert!(pass
            .vertices()
            .iter()
            .all(|v| v.position.iter().all(|c| c.is_finite())));
    }

    fn gradient_pass(clip: Option<Rect>) -> UiPass {
        let mut list = DrawList::new();
        if let Some(clip) = clip {
            list.push_clip(clip);
        }
        let top = [1.0, 0.0, 0.0, 1.0];
        let bottom = [0.0, 0.0, 1.0, 0.0];
        list.vertical_gradient(Rect::new(0.0, 0.0, 10.0, 100.0), top, bottom);
        let mut pass = UiPass::new(100, 100);
        pass.rebuild(&list, &atlas());
        pass
    }

    #[test]
    fn a_vertical_gradient_is_two_triangles_with_the_edge_colours() {
        let pass = gradient_pass(None);
        let vertices = pass.vertices();
        assert_eq!(vertices.len(), 6);
        for vertex in vertices {
            let expected = if vertex.position[1] > 0.0 {
                [1.0, 0.0, 0.0, 1.0]
            } else {
                [0.0, 0.0, 1.0, 0.0]
            };
            assert_eq!(vertex.color, expected);
        }
    }

    #[test]
    fn a_clipped_gradient_keeps_its_slope() {
        let pass = gradient_pass(Some(Rect::new(0.0, 25.0, 100.0, 50.0)));
        let top = pass
            .vertices()
            .iter()
            .find(|vertex| vertex.position == ndc(0.0, 25.0))
            .map(|vertex| vertex.color);
        assert_eq!(top, Some([0.75, 0.0, 0.25, 0.75]));
    }

    #[test]
    fn a_gradient_outside_the_clip_draws_nothing() {
        let pass = gradient_pass(Some(Rect::new(50.0, 0.0, 10.0, 10.0)));
        assert!(pass.vertices().is_empty());
    }

    fn ndc(x: f32, y: f32) -> [f32; 2] {
        [2.0 * x / 100.0 - 1.0, 1.0 - 2.0 * y / 100.0]
    }
}

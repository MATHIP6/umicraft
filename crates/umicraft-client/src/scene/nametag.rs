// SPDX-License-Identifier: MIT OR Apache-2.0

//! Name tags above players and named mobs.
//!
//! Vanilla draws the tag as a billboard in the world (MCP
//! `Render.renderLivingLabel`, `RendererLivingEntity.renderName`): the text
//! is 0.0266667 blocks per font pixel, on a 25 % black box, turned to face
//! the camera. Here the anchor is projected to the screen and the text laid
//! out flat with the scale perspective gives it, at the depth of the anchor.
//! The renderer draws it in the world pass (`umicraft_render::Nametag`): a
//! standing player's box and a faint copy of the text show through terrain,
//! the full text only where nothing hides it; a crouching player's tag is
//! only the box and the faint text, hidden by terrain.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Vec3, Vec4};
use umicraft_game::entity::meta::Variant;
use umicraft_game::entity::{EntityKind, EntityRenderSnapshot};
use umicraft_game::hud::team_names::SCORE_LABEL_RANGE_SQ;
use umicraft_modhost::{EntityLook, LookTable, TagFrame, TagLook, TagState, TagTeams};
use umicraft_render::{Camera, Nametag};
use umicraft_ui::{Color, DrawList, FontAtlas, Rect, TextStyle};

/// World size of one font pixel of a tag (MCP `0.016666668 * 1.6`).
const WORLD_PER_FONT_PIXEL: f32 = 0.026_666_67;
/// Blocks above the hitbox where the tag sits.
const ABOVE_HEAD: f32 = 0.5;
/// How much a crouching player's tag drops: the model sinks 0.125 and the
/// tag sits 0.25 lower (MCP `renderName`, `translate(0, 9.374999, 0)`).
const SNEAK_DROP: f32 = 0.375;
/// Distance in blocks beyond which a tag is not drawn, and the one for a
/// crouching player.
const TAG_RANGE: f32 = 64.0;
const SNEAK_TAG_RANGE: f32 = 32.0;
/// Opacity of the box behind the text.
const BOX_COLOR: Color = [0.0, 0.0, 0.0, 0.25];
const WHITE: Color = [1.0, 1.0, 1.0, 1.0];
/// The alpha of the see-through copy of the text (`0x20FFFFFF`).
const FAINT_ALPHA: f32 = 32.0 / 255.0;
/// Height of a font glyph box in font pixels.
const FONT_HEIGHT: f32 = 9.0;

/// A tag placed on the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedTag {
    /// The text with its formatting codes.
    pub text: Arc<str>,
    /// Screen position of the middle of the top edge of the text, in pixels.
    pub anchor: [f32; 2],
    /// Pixels per font pixel.
    pub scale: f32,
    /// Normalised device depth of the anchor, as the world pass writes it.
    pub depth: f32,
    /// Whether the player is crouching, which keeps the tag behind terrain.
    pub sneaking: bool,
    /// Alpha of the text where nothing hides it (1 in vanilla).
    pub opacity: f32,
    /// Alpha of the copy of the text seen through terrain (`0x20` in vanilla).
    pub wall_opacity: f32,
    /// A one-pixel frame around the box (API 1.7 looks), or the tint of
    /// `frame_image`.
    pub frame: Option<Color>,
    /// A mod's frame image around the box (API 1.10).
    pub frame_image: Option<Arc<TagFrame>>,
    /// Whether the frame image's tint cycles through the hues.
    pub chromatic: bool,
}

/// What the tags need from the external mods' looks (API 1.7, ADR-0110).
#[derive(Debug, Clone, Copy)]
pub struct TagViewer<'a> {
    /// The looks of the mods.
    pub looks: &'a LookTable,
    /// The entity the local player points at.
    pub pointed: Option<i32>,
    /// The local player's scoreboard team.
    pub own_team: Option<&'a str>,
    /// The scoreboard team of the entities near the player, by id.
    pub teams: &'a HashMap<i32, String>,
}

impl TagViewer<'_> {
    /// A viewer for a client without looks.
    #[must_use]
    #[cfg(test)]
    pub fn none() -> TagViewer<'static> {
        static EMPTY_LOOKS: std::sync::OnceLock<LookTable> = std::sync::OnceLock::new();
        static EMPTY_TEAMS: std::sync::OnceLock<HashMap<i32, String>> = std::sync::OnceLock::new();
        TagViewer {
            looks: EMPTY_LOOKS.get_or_init(LookTable::default),
            pointed: None,
            own_team: None,
            teams: EMPTY_TEAMS.get_or_init(HashMap::new),
        }
    }

    /// Whether `rule` lets the local player see the tag of entity `id`.
    fn team_allows(&self, rule: TagTeams, id: i32) -> bool {
        let entity_team = self.teams.get(&id).map(String::as_str);
        match rule {
            TagTeams::Always => true,
            TagTeams::Never => self.own_team.is_none(),
            TagTeams::HideOther => self.own_team.is_none() || self.own_team == entity_team,
            TagTeams::HideOwn => self.own_team.is_none() || self.own_team != entity_team,
        }
    }
}

/// How one tag of an entity is drawn this frame.
#[derive(Debug, Clone)]
struct Style {
    range: f32,
    scale: f32,
    opacity: f32,
    wall_opacity: f32,
    teams: TagTeams,
    frame: Option<Color>,
    frame_image: Option<Arc<TagFrame>>,
    chromatic: bool,
}

impl Style {
    fn vanilla(sneaking: bool) -> Self {
        Self {
            range: if sneaking { SNEAK_TAG_RANGE } else { TAG_RANGE },
            scale: 1.0,
            opacity: 1.0,
            wall_opacity: FAINT_ALPHA,
            teams: TagTeams::Always,
            frame: None,
            frame_image: None,
            chromatic: false,
        }
    }

    /// The vanilla style with `look`'s values for the entity's state laid over it.
    fn of(look: Option<&TagLook>, sneaking: bool, pointed: bool) -> Self {
        let mut style = Self::vanilla(sneaking);
        let Some(look) = look else {
            return style;
        };
        let mut apply = |state: &TagState| {
            style.range = state.distance.unwrap_or(style.range);
            style.scale = state.scale.unwrap_or(style.scale);
            style.opacity = state.opacity.unwrap_or(style.opacity);
            style.wall_opacity = state.wall_opacity.unwrap_or(style.wall_opacity);
            style.teams = state.teams;
        };
        apply(if sneaking {
            &look.sneaking
        } else {
            &look.normal
        });
        if pointed {
            // The pointed state only refines the opacity, the scale and the teams.
            let state = &look.pointed;
            style.scale = state.scale.unwrap_or(style.scale);
            style.opacity = state.opacity.unwrap_or(style.opacity);
            if state.teams != TagTeams::Always {
                style.teams = state.teams;
            }
        }
        style.frame = look.frame;
        style.frame_image.clone_from(&look.frame_image);
        style.chromatic = look.chromatic;
        style
    }
}

/// Where each visible tag goes on a `width` x `height` screen.
///
/// `entities` must be relative to the render origin of `camera` (the origin
/// given to `WorldView::entities`), so the projection works on small numbers
/// even at x = 1 000 000 (F2-1b).
#[must_use]
#[cfg(test)]
pub fn place_tags(
    entities: &[EntityRenderSnapshot],
    camera: &Camera,
    width: f32,
    height: f32,
) -> Vec<PlacedTag> {
    let mut out = Vec::new();
    place_tags_into(entities, camera, width, height, TagViewer::none(), &mut out);
    out
}

/// Projects visible entity nametags into a reusable `out` buffer without
/// allocating intermediate per-entity `Vec`s.
pub fn place_tags_into(
    entities: &[EntityRenderSnapshot],
    camera: &Camera,
    width: f32,
    height: f32,
    viewer: TagViewer<'_>,
    out: &mut Vec<PlacedTag>,
) {
    out.clear();
    let view_projection = camera.view_projection_from(camera.render_origin());
    let eye = camera.relative_eye();
    let forward = camera.forward();
    let up = camera.horizontal_right().cross(forward);
    for entity in entities {
        let look = if viewer.looks.is_empty() {
            None
        } else {
            viewer.looks.get(entity.id.0, entity.uuid)
        };
        let sneaking = entity.kind == EntityKind::Player && entity.flags.is_sneaking();
        let pointed = viewer.pointed == Some(entity.id.0);
        let main = look.as_ref().and_then(|look| look.tags[0].as_ref());
        // A main look's text replaces the name; an empty one keeps it.
        let text = match main {
            Some(tag) if !tag.text.is_empty() => Some(&tag.text),
            _ => entity.name_tag.as_ref(),
        };
        let has_lines = look.as_ref().is_some_and(|look| {
            look.tags[1..]
                .iter()
                .flatten()
                .any(|tag| !tag.text.is_empty())
        });
        if text.is_none() && !has_lines {
            continue;
        }
        let style = Style::of(main, sneaking, pointed);
        let distance = entity.position.distance(eye);
        // `renderName` lowers the label of a child by half its height.
        let (body, child) = hitbox(entity);
        let body = body * look.as_ref().map_or(1.0, height_scale);
        let lift = body + ABOVE_HEAD - if child { body / 2.0 } else { 0.0 };
        let lift = if sneaking { lift - SNEAK_DROP } else { lift };
        let anchor = entity.position + Vec3::Y * lift;
        let Some([top_x, top_y, depth]) = project(view_projection, anchor, width, height) else {
            continue;
        };
        let top = [top_x, top_y];
        let Some(above) = project(
            view_projection,
            anchor + up * WORLD_PER_FONT_PIXEL,
            width,
            height,
        ) else {
            continue;
        };
        // A font pixel is as many screen pixels as `up` moves it.
        let pixel = (top[1] - above[1]).abs();
        if pixel <= 0.0 {
            continue;
        }
        let placed = |text: Arc<str>, anchor: [f32; 2], style: &Style| PlacedTag {
            text,
            anchor,
            scale: pixel * style.scale,
            depth,
            sneaking,
            opacity: style.opacity,
            wall_opacity: style.wall_opacity,
            frame: style.frame,
            frame_image: style.frame_image.clone(),
            chromatic: style.chromatic,
        };
        let line_step = FONT_HEIGHT * 1.15 * pixel;
        if let Some(look) = &look {
            // The lines above and below follow their own rules.
            let main_scale = if text.is_some() { style.scale } else { 0.0 };
            for (slot, offset) in [(1, -1.0), (2, 1.0)] {
                let Some(tag) = look.tags[slot].as_ref().filter(|tag| !tag.text.is_empty()) else {
                    continue;
                };
                let line = Style::of(Some(tag), sneaking, pointed);
                if distance >= line.range || !viewer.team_allows(line.teams, entity.id.0) {
                    continue;
                }
                // Above: one of its own lines higher; below: under the main text.
                let step = if offset < 0.0 { line.scale } else { main_scale };
                let anchor = [top[0], top[1] + offset * line_step * step];
                out.push(placed(Arc::clone(&tag.text), anchor, &line));
            }
        }
        let Some(text) = text else {
            continue;
        };
        if distance >= style.range || !viewer.team_allows(style.teams, entity.id.0) {
            continue;
        }
        let placed = |text: Arc<str>, anchor: [f32; 2]| placed(text, anchor, &style);
        let near = f64::from(entity.position.distance_squared(eye)) < SCORE_LABEL_RANGE_SQ;
        match text.split_once('\n') {
            // `RenderPlayer.renderOffsetLivingLabel`: the score line sits
            // where the tag would, and the name is lifted over it by
            // 1.15 line heights. A crouching player's tag goes through
            // `renderName`'s own branch, which has no score line, and the
            // score needs the player within 10 blocks.
            Some((name, _)) if sneaking || !near => {
                out.push(placed(Arc::from(name), top));
            }
            Some((name, score)) => {
                out.push(placed(Arc::from(score), top));
                out.push(placed(
                    Arc::from(name),
                    [top[0], top[1] - line_step * style.scale],
                ));
            }
            None => {
                out.push(placed(Arc::clone(text), top));
            }
        }
    }
}

/// The height factor a look draws the entity with.
fn height_scale(look: &EntityLook) -> f32 {
    look.body
        .and_then(|body| body.scale)
        .map_or(1.0, |scale| scale[1])
}

/// The hitbox height under the tag and whether the entity counts as a child
/// (MCP `Entity.height`, `isChild`). An armour stand is 1.975 high, a marker
/// has no size at all (`EntityArmorStand.func_181550_a`) and a small one is a
/// child.
fn hitbox(entity: &EntityRenderSnapshot) -> (f32, bool) {
    match &entity.meta.variant {
        Variant::ArmorStand(stand) => (
            if stand.marker() {
                0.0
            } else {
                entity.kind.height()
            },
            stand.small(),
        ),
        _ => (entity.kind.height(), entity.meta.baby),
    }
}

/// The screen position and the depth of a world point, `None` behind the
/// camera.
fn project(view_projection: glam::Mat4, point: Vec3, width: f32, height: f32) -> Option<[f32; 3]> {
    let clip = view_projection * Vec4::new(point.x, point.y, point.z, 1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let (x, y) = (clip.x / clip.w, clip.y / clip.w);
    Some([
        (x * 0.5 + 0.5) * width,
        (0.5 - y * 0.5) * height,
        clip.z / clip.w,
    ])
}

/// The tags as the renderer draws them (MCP `Render.renderLivingLabel`): the
/// box, then the text at `0x20FFFFFF` without the depth test, then the text at
/// full strength with it. A crouching player's tag (`renderName`) has the
/// box and the faint text only, both under the depth test.
#[must_use]
#[cfg(test)]
pub fn draw_tags(font: &FontAtlas, tags: &[PlacedTag]) -> Vec<Nametag> {
    let mut out = Vec::with_capacity(tags.len());
    draw_tags_into(font, tags, 0.0, &mut out);
    out
}

/// How long a chromatic frame takes to go through the hues, in seconds.
const CHROMATIC_PERIOD: f32 = 3.0;

/// The tint of a frame image: its colour (white without one), or at
/// `seconds` the hue of the cycle with the colour's alpha.
fn frame_tint(color: Option<Color>, chromatic: bool, seconds: f32) -> Color {
    let base = color.unwrap_or([1.0; 4]);
    if !chromatic {
        return base;
    }
    let hue = (seconds / CHROMATIC_PERIOD).rem_euclid(1.0) * 6.0;
    let channel = |offset: f32| {
        let k = (offset + hue).rem_euclid(6.0);
        1.0 - (k.min(4.0 - k).clamp(0.0, 1.0))
    };
    [channel(5.0), channel(3.0), channel(1.0), base[3]]
}

/// Draws the six pieces of `frame` around `around` (the tag's box), `scale`
/// screen pixels per tag unit (ADR-0113): the left pieces follow its left
/// edge, the right pieces its right edge, the centre ones its middle; the top
/// pieces its top edge, the bottom ones its bottom edge.
fn draw_frame(list: &mut DrawList, frame: &TagFrame, around: Rect, scale: f32, tint: Color) {
    let pixel = scale * frame.scale;
    let (width, height) = (frame.width as f32, frame.height as f32);
    let [left, top, right, bottom] = frame.anchor;
    let (cut_left, cut_right) = (frame.left as f32, width - frame.right as f32);
    let cut_top = frame.top as f32;
    // Each band: the image range, and where the image's 0 lands on screen.
    let columns = [
        (0.0, cut_left, around.x - left * pixel),
        (
            cut_left,
            cut_right,
            around.x + around.width / 2.0 - width / 2.0 * pixel,
        ),
        (cut_right, width, around.right() - right * pixel),
    ];
    let rows = [
        (0.0, cut_top, around.y - top * pixel),
        (cut_top, height, around.bottom() - bottom * pixel),
    ];
    for &(x0, x1, origin_x) in columns.iter().filter(|c| c.1 > c.0) {
        for &(y0, y1, origin_y) in rows.iter().filter(|r| r.1 > r.0) {
            list.texture(
                frame.id,
                [x0 / width, y0 / height, x1 / width, y1 / height],
                Rect::new(
                    origin_x + x0 * pixel,
                    origin_y + y0 * pixel,
                    (x1 - x0) * pixel,
                    (y1 - y0) * pixel,
                ),
                tint,
            );
        }
    }
}

/// Draws the outline of `frame` around `around` (the tag's box): one-unit lines
/// whose outside is `frame.outline` units away, the sides fading from the top
/// line's opacity to the bottom one's. The lines do not overlap.
fn draw_outline(list: &mut DrawList, frame: &TagFrame, around: Rect, scale: f32, tint: Color) {
    let outer = grown(around, frame.outline * scale);
    let [top, bottom] = frame
        .outline_opacity
        .map(|opacity| [tint[0], tint[1], tint[2], tint[3] * opacity]);
    let side = outer.height - 2.0 * scale;
    list.rect(Rect::new(outer.x, outer.y, outer.width, scale), top);
    list.rect(
        Rect::new(outer.x, outer.bottom() - scale, outer.width, scale),
        bottom,
    );
    for x in [outer.x, outer.right() - scale] {
        list.vertical_gradient(Rect::new(x, outer.y + scale, scale, side), top, bottom);
    }
}

/// `rect` with every side moved out by `by`.
fn grown(rect: Rect, by: f32) -> Rect {
    Rect::new(
        rect.x - by,
        rect.y - by,
        rect.width + 2.0 * by,
        rect.height + 2.0 * by,
    )
}

/// Every frame image the looks of `looks` use, once each, for the renderer.
#[must_use]
pub fn tag_frames(looks: &LookTable) -> Vec<Arc<TagFrame>> {
    let mut frames: Vec<Arc<TagFrame>> = Vec::new();
    let all = looks.by_entity.values().chain(looks.by_player.values());
    for frame in all.flat_map(|look| {
        look.tags
            .iter()
            .flatten()
            .filter_map(|tag| tag.frame_image.as_ref())
    }) {
        if !frames.iter().any(|known| known.id == frame.id) {
            frames.push(Arc::clone(frame));
        }
    }
    frames
}

/// Draws `tags` into a reusable `out` buffer, retaining `Vec<Nametag>` capacity.
/// `seconds` drives the chromatic frames.
pub fn draw_tags_into(font: &FontAtlas, tags: &[PlacedTag], seconds: f32, out: &mut Vec<Nametag>) {
    out.clear();
    out.reserve(tags.len());
    for tag in tags {
        let runs = format_runs(&tag.text);
        let width: f32 = if runs.len() == 1 {
            font.measure(&runs[0].0, tag.scale)
        } else {
            let plain: String = runs.iter().map(|(text, _)| text.as_str()).collect();
            font.measure(&plain, tag.scale)
        };
        let [cx, top] = tag.anchor;
        let left = cx - width / 2.0;
        let mut backdrop = DrawList::new();
        let frame_box = Rect::new(
            left - tag.scale,
            top - tag.scale,
            width + 2.0 * tag.scale,
            FONT_HEIGHT * tag.scale,
        );
        let outline = tag.frame_image.as_ref().map_or(0.0, |frame| frame.outline);
        // An outlined tag's background reaches the inside of the lines.
        let filled = grown(frame_box, (outline - 1.0).max(0.0) * tag.scale);
        backdrop.rect(filled, BOX_COLOR);
        if let Some(frame) = &tag.frame_image {
            let tint = frame_tint(tag.frame, tag.chromatic, seconds);
            if outline > 0.0 {
                draw_outline(&mut backdrop, frame, frame_box, tag.scale, tint);
            }
            draw_frame(&mut backdrop, frame, frame_box, tag.scale, tint);
        } else if let Some(color) = tag.frame {
            // One font pixel wide, around the box.
            let (x, y, w, h, t) = (
                frame_box.x - tag.scale,
                frame_box.y - tag.scale,
                frame_box.width + 2.0 * tag.scale,
                frame_box.height + 2.0 * tag.scale,
                tag.scale,
            );
            for edge in [
                Rect::new(x, y, w, t),
                Rect::new(x, y + h - t, w, t),
                Rect::new(x, y + t, t, h - 2.0 * t),
                Rect::new(x + w - t, y + t, t, h - 2.0 * t),
            ] {
                backdrop.rect(edge, color);
            }
        }
        let text = |alpha: f32, list: &mut DrawList| {
            let mut x = left;
            for (run, color) in &runs {
                let color = [color[0], color[1], color[2], alpha];
                list.text([x, top], run.clone(), TextStyle::new(tag.scale, color));
                x += font.measure(run, tag.scale);
            }
        };
        text(tag.wall_opacity, &mut backdrop);
        let mut full = DrawList::new();
        let (always, tested) = if tag.sneaking {
            (DrawList::new(), backdrop)
        } else {
            text(tag.opacity, &mut full);
            (backdrop, full)
        };
        out.push(Nametag {
            always,
            tested,
            depth: tag.depth,
        });
    }
}

/// The colours of the formatting codes `0`-`f` (MCP `EnumChatFormatting`).
const PALETTE: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00],
    [0x00, 0x00, 0xAA],
    [0x00, 0xAA, 0x00],
    [0x00, 0xAA, 0xAA],
    [0xAA, 0x00, 0x00],
    [0xAA, 0x00, 0xAA],
    [0xFF, 0xAA, 0x00],
    [0xAA, 0xAA, 0xAA],
    [0x55, 0x55, 0x55],
    [0x55, 0x55, 0xFF],
    [0x55, 0xFF, 0x55],
    [0x55, 0xFF, 0xFF],
    [0xFF, 0x55, 0x55],
    [0xFF, 0x55, 0xFF],
    [0xFF, 0xFF, 0x55],
    [0xFF, 0xFF, 0xFF],
];

/// Splits a text with `§` codes into runs of one colour. `§r` and the style
/// codes (`k` to `o`) reset or are dropped; text starts white.
fn format_runs(text: &str) -> Vec<(String, Color)> {
    let mut runs: Vec<(String, Color)> = Vec::new();
    let mut color = WHITE;
    let mut current = String::new();
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        if character != '§' {
            current.push(character);
            continue;
        }
        let Some(code) = chars.next() else {
            break;
        };
        let next = match code.to_ascii_lowercase() {
            digit @ ('0'..='9' | 'a'..='f') => {
                let index = digit.to_digit(16).unwrap_or(15) as usize;
                let [r, g, b] = PALETTE[index];
                Some([
                    f32::from(r) / 255.0,
                    f32::from(g) / 255.0,
                    f32::from(b) / 255.0,
                    1.0,
                ])
            }
            'r' => Some(WHITE),
            // Styles do not change the colour; the font has no bold or italic.
            _ => None,
        };
        if let Some(next) = next {
            if !current.is_empty() {
                runs.push((std::mem::take(&mut current), color));
            }
            color = next;
        }
    }
    if !current.is_empty() {
        runs.push((current, color));
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;
    use umicraft_game::entity::{EntityFlags, EntityId};

    fn tagged(kind: EntityKind, position: Vec3, text: &str) -> EntityRenderSnapshot {
        let mut entity = EntityRenderSnapshot::new(EntityId(1), kind, position);
        entity.name_tag = Some(Arc::from(text));
        entity
    }

    /// A camera at the origin looking south (towards +Z).
    fn camera() -> Camera {
        let mut camera = Camera::new(Vec3::ZERO, std::f32::consts::PI, 0.0);
        camera.set_aspect(1280, 720);
        camera
    }

    fn placed(sneaking: bool) -> PlacedTag {
        PlacedTag {
            text: Arc::from("§cBob"),
            anchor: [100.0, 50.0],
            scale: 2.0,
            depth: 0.9,
            sneaking,
            opacity: 1.0,
            wall_opacity: FAINT_ALPHA,
            frame: None,
            frame_image: None,
            chromatic: false,
        }
    }

    fn frame() -> Arc<TagFrame> {
        frame_with(0.0)
    }

    fn frame_with(outline: f32) -> Arc<TagFrame> {
        let frame = umicraft_modhost::TagFrameParts {
            width: 64,
            height: 32,
            left: 8,
            right: 8,
            top: 16,
            scale: 0.5,
            anchor: [2.0, 9.0, 62.0, 23.0],
            outline,
            outline_opacity: [1.0, 0.25],
            rgba: vec![255; 64 * 32 * 4].into(),
        };
        Arc::new(frame.validate().unwrap())
    }

    #[test]
    fn a_frame_image_is_cut_in_six_pieces_that_follow_the_box() {
        let frame = frame();
        let mut tag = placed(false);
        tag.frame = Some([0.0, 1.0, 0.0, 1.0]);
        tag.frame_image = Some(Arc::clone(&frame));
        let font = FontAtlas::fallback();
        let width = font.measure("Bob", 2.0);
        let tags = draw_tags(&font, &[tag]);
        let pieces: Vec<([f32; 4], Rect, Color)> = tags[0]
            .always
            .commands()
            .iter()
            .filter_map(|command| match *command {
                umicraft_ui::DrawCommand::Texture {
                    key,
                    src,
                    dst,
                    color,
                } if key == frame.id => Some((src, dst, color)),
                _ => None,
            })
            .collect();
        assert_eq!(pieces.len(), 6);
        // The box: one font pixel (2 screen pixels) around the text.
        let (box_x, box_y) = (100.0 - width / 2.0 - 2.0, 50.0 - 2.0);
        let (box_right, box_bottom) = (box_x + width + 4.0, box_y + 18.0);
        // One image pixel is half a tag unit, one screen pixel at scale 2.
        let (top_left, bottom_left) = (pieces[0], pieces[1]);
        assert_eq!(top_left.0, [0.0, 0.0, 8.0 / 64.0, 0.5]);
        assert_eq!(top_left.1, Rect::new(box_x - 2.0, box_y - 9.0, 8.0, 16.0));
        assert_eq!(
            bottom_left.1,
            Rect::new(box_x - 2.0, box_bottom - 7.0, 8.0, 16.0)
        );
        let (top_middle, top_right) = (pieces[2], pieces[4]);
        assert_eq!(top_middle.1.x + top_middle.1.width / 2.0, 100.0);
        assert_eq!(top_middle.1.width, 48.0);
        assert_eq!(top_right.1.x + 6.0, box_right);
        assert!(pieces.iter().all(|piece| piece.2 == [0.0, 1.0, 0.0, 1.0]));
        // The one-pixel frame is not drawn with an image.
        let rects = tags[0]
            .always
            .commands()
            .iter()
            .filter(|command| matches!(command, umicraft_ui::DrawCommand::Rect { .. }))
            .count();
        assert_eq!(rects, 1);
    }

    #[test]
    fn an_outline_stretches_with_the_box_and_the_background_reaches_it() {
        let mut tag = placed(false);
        tag.frame = Some([0.0, 1.0, 0.0, 1.0]);
        tag.frame_image = Some(frame_with(3.0));
        let font = FontAtlas::fallback();
        let width = font.measure("Bob", 2.0);
        let tags = draw_tags(&font, &[tag]);
        let commands = tags[0].always.commands();
        // The box: one unit (2 screen pixels) around the text, 9 units high.
        let (box_x, box_y, box_w) = (100.0 - width / 2.0 - 2.0, 48.0, width + 4.0);
        let rects: Vec<(Rect, Color)> = commands
            .iter()
            .filter_map(|command| match *command {
                umicraft_ui::DrawCommand::Rect { rect, color } => Some((rect, color)),
                _ => None,
            })
            .collect();
        let (top, bottom) = ([0.0, 1.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.25]);
        let (x, w) = (box_x - 6.0, box_w + 12.0);
        assert_eq!(
            rects,
            [
                (
                    Rect::new(box_x - 4.0, box_y - 4.0, box_w + 8.0, 26.0),
                    BOX_COLOR
                ),
                (Rect::new(x, box_y - 6.0, w, 2.0), top),
                (Rect::new(x, box_y + 22.0, w, 2.0), bottom),
            ]
        );
        let sides: Vec<Rect> = commands
            .iter()
            .filter_map(|command| match *command {
                umicraft_ui::DrawCommand::VerticalGradient {
                    rect,
                    top: from,
                    bottom: to,
                } if from == top && to == bottom => Some(rect),
                _ => None,
            })
            .collect();
        assert_eq!(
            sides,
            [
                Rect::new(x, box_y - 4.0, 2.0, 26.0),
                Rect::new(x + w - 2.0, box_y - 4.0, 2.0, 26.0),
            ]
        );
        // Under the image.
        let position = |wanted: fn(&umicraft_ui::DrawCommand) -> bool| {
            commands.iter().position(wanted).unwrap()
        };
        assert!(
            position(|c| matches!(c, umicraft_ui::DrawCommand::VerticalGradient { .. }))
                < position(|c| matches!(c, umicraft_ui::DrawCommand::Texture { .. }))
        );
    }

    #[test]
    fn a_chromatic_tint_goes_round_the_hues_and_keeps_the_alpha() {
        let half = Some([1.0, 1.0, 1.0, 0.5]);
        assert_eq!(frame_tint(half, true, 0.0), [1.0, 0.0, 0.0, 0.5]);
        assert_eq!(frame_tint(half, true, 1.0), [0.0, 1.0, 0.0, 0.5]);
        assert_eq!(frame_tint(half, true, 2.0), [0.0, 0.0, 1.0, 0.5]);
        assert_eq!(frame_tint(half, true, 3.0), [1.0, 0.0, 0.0, 0.5]);
        assert_eq!(frame_tint(None, false, 1.0), [1.0; 4]);
        assert_eq!(frame_tint(half, false, 1.0), [1.0, 1.0, 1.0, 0.5]);
    }

    #[test]
    fn the_frames_of_the_looks_are_listed_once() {
        let frame = frame();
        let mut look = tag_look("a", TagState::default());
        look.frame_image = Some(Arc::clone(&frame));
        let mut entity = EntityLook::default();
        entity.tags[0] = Some(look.clone());
        entity.tags[1] = Some(look);
        let mut table = LookTable::default();
        table.by_entity.insert(1, entity.clone());
        table.by_player.insert([0; 16], entity);
        let frames = tag_frames(&table);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].id, frame.id);
    }

    fn texts(list: &DrawList) -> Vec<f32> {
        list.commands()
            .iter()
            .filter_map(|command| match command {
                umicraft_ui::DrawCommand::Text { style, .. } => Some(style.color[3]),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_standing_tag_shows_through_terrain_faintly_and_fully_where_visible() {
        let [tag] = &draw_tags(&FontAtlas::fallback(), &[placed(false)])[..] else {
            panic!("one tag");
        };
        assert_eq!(tag.depth, 0.9);
        // The box and the faint text have no depth test, the full text has.
        assert!(!tag.always.commands().is_empty());
        assert_eq!(texts(&tag.always), [FAINT_ALPHA]);
        assert_eq!(texts(&tag.tested), [1.0]);
    }

    fn with_looks(
        entities: &[EntityRenderSnapshot],
        looks: &LookTable,
        own_team: Option<&str>,
        teams: &HashMap<i32, String>,
    ) -> Vec<PlacedTag> {
        let mut out = Vec::new();
        let viewer = TagViewer {
            looks,
            pointed: None,
            own_team,
            teams,
        };
        place_tags_into(entities, &camera(), 1280.0, 720.0, viewer, &mut out);
        out
    }

    fn tag_look(text: &str, normal: TagState) -> TagLook {
        TagLook {
            text: Arc::from(text),
            frame: Some([1.0, 0.0, 0.0, 1.0]),
            frame_image: None,
            chromatic: false,
            normal,
            sneaking: TagState::default(),
            pointed: TagState::default(),
        }
    }

    #[test]
    fn a_tag_look_replaces_the_text_range_opacity_and_scale_and_adds_lines() {
        let bob = tagged(EntityKind::Player, Vec3::new(0.0, 0.0, 20.0), "Bob");
        let plain = with_looks(
            std::slice::from_ref(&bob),
            &LookTable::default(),
            None,
            &HashMap::new(),
        );
        let mut look = EntityLook::default();
        look.tags[0] = Some(tag_look(
            "§6Bobby",
            TagState {
                distance: Some(10.0),
                ..TagState::default()
            },
        ));
        let mut looks = LookTable::default();
        looks.by_entity.insert(1, look.clone());
        // Beyond its 10 blocks the tag is gone.
        assert!(with_looks(std::slice::from_ref(&bob), &looks, None, &HashMap::new()).is_empty());

        look.tags[0] = Some(tag_look(
            "§6Bobby",
            TagState {
                opacity: Some(0.5),
                wall_opacity: Some(0.0),
                scale: Some(2.0),
                ..TagState::default()
            },
        ));
        look.tags[1] = Some(tag_look("Above", TagState::default()));
        look.tags[2] = Some(tag_look("", TagState::default()));
        looks.by_entity.insert(1, look);
        let tags = with_looks(std::slice::from_ref(&bob), &looks, None, &HashMap::new());
        let texts: Vec<&str> = tags.iter().map(|tag| &*tag.text).collect();
        // The empty line below is not drawn.
        assert_eq!(texts, ["Above", "§6Bobby"]);
        let main = &tags[1];
        assert_eq!((main.opacity, main.wall_opacity), (0.5, 0.0));
        assert!((main.scale - plain[0].scale * 2.0).abs() < 1e-4);
        assert_eq!(main.frame, Some([1.0, 0.0, 0.0, 1.0]));
        assert!(tags[0].anchor[1] < main.anchor[1], "the line is above");
    }

    #[test]
    fn team_rules_hide_a_tag_from_the_right_players() {
        let bob = tagged(EntityKind::Player, Vec3::new(0.0, 0.0, 5.0), "Bob");
        let mut teams = HashMap::new();
        teams.insert(1, "red".to_owned());
        let shown = |rule, own: Option<&str>| {
            let mut look = EntityLook::default();
            look.tags[0] = Some(tag_look(
                "",
                TagState {
                    teams: rule,
                    ..TagState::default()
                },
            ));
            let mut looks = LookTable::default();
            looks.by_entity.insert(1, look);
            !with_looks(std::slice::from_ref(&bob), &looks, own, &teams).is_empty()
        };
        assert!(shown(TagTeams::Never, None));
        assert!(!shown(TagTeams::Never, Some("red")));
        assert!(shown(TagTeams::HideOther, Some("red")));
        assert!(!shown(TagTeams::HideOther, Some("blue")));
        assert!(!shown(TagTeams::HideOwn, Some("red")));
        assert!(shown(TagTeams::HideOwn, Some("blue")));
        assert!(shown(TagTeams::Always, Some("blue")));
    }

    #[test]
    fn a_crouching_tag_is_only_the_faint_text_behind_the_depth_test() {
        let [tag] = &draw_tags(&FontAtlas::fallback(), &[placed(true)])[..] else {
            panic!("one tag");
        };
        assert!(tag.always.commands().is_empty());
        assert_eq!(texts(&tag.tested), [FAINT_ALPHA]);
        assert!(tag.tested.commands().len() > 1, "the box comes with it");
    }

    #[test]
    fn a_placed_tag_carries_the_depth_of_its_anchor_and_the_crouch() {
        let tags = place_tags(
            &[tagged(EntityKind::Player, Vec3::new(0.0, 0.0, 5.0), "Bob")],
            &camera(),
            1280.0,
            720.0,
        );
        assert!(
            tags[0].depth > 0.0 && tags[0].depth < 1.0,
            "{}",
            tags[0].depth
        );
        assert!(!tags[0].sneaking);
        let far = place_tags(
            &[tagged(EntityKind::Player, Vec3::new(0.0, 0.0, 20.0), "Bob")],
            &camera(),
            1280.0,
            720.0,
        );
        assert!(far[0].depth > tags[0].depth, "farther is deeper");
    }

    #[test]
    fn a_tag_in_front_is_placed_above_the_head_and_scaled_by_distance() {
        let near = place_tags(
            &[tagged(EntityKind::Player, Vec3::new(0.0, 0.0, 5.0), "Bob")],
            &camera(),
            1280.0,
            720.0,
        );
        let far = place_tags(
            &[tagged(EntityKind::Player, Vec3::new(0.0, 0.0, 20.0), "Bob")],
            &camera(),
            1280.0,
            720.0,
        );
        assert_eq!(near.len(), 1);
        assert!((near[0].anchor[0] - 640.0).abs() < 1.0, "centred");
        assert!(
            near[0].anchor[1] < 360.0,
            "above the eye line: {:?}",
            near[0].anchor
        );
        assert!(
            (near[0].scale / far[0].scale - 4.0).abs() < 0.3,
            "1/d scale"
        );
    }

    #[test]
    fn the_score_line_needs_a_standing_player_within_ten_blocks() {
        let label = "Bob\n7 hp";
        let tags = |z: f32, flags: EntityFlags| {
            let mut entity = tagged(EntityKind::Player, Vec3::new(0.0, 0.0, z), label);
            entity.flags = flags;
            place_tags(&[entity], &camera(), 1280.0, 720.0)
        };
        let standing = EntityFlags::default();
        assert_eq!(tags(9.0, standing).len(), 2, "name and score");
        let far = tags(11.0, standing);
        assert_eq!(far.len(), 1, "too far for the score");
        assert_eq!(&*far[0].text, "Bob");
        let crouching = tags(5.0, EntityFlags::new(0x02, 0x7F));
        assert_eq!(crouching.len(), 1, "no score line while crouching");
    }

    #[test]
    fn tags_behind_the_camera_or_out_of_range_are_dropped() {
        let behind = tagged(EntityKind::Player, Vec3::new(0.0, 0.0, -5.0), "Bob");
        let far = tagged(EntityKind::Player, Vec3::new(0.0, 0.0, 70.0), "Bob");
        assert!(place_tags(&[behind, far], &camera(), 1280.0, 720.0).is_empty());
    }

    #[test]
    fn a_crouching_player_has_a_shorter_range() {
        let mut crouching = tagged(EntityKind::Player, Vec3::new(0.0, 0.0, 40.0), "Bob");
        crouching.flags = EntityFlags::new(0x02, 0x7F);
        let standing = tagged(EntityKind::Player, Vec3::new(0.0, 0.0, 40.0), "Bob");
        assert!(place_tags(&[crouching], &camera(), 1280.0, 720.0).is_empty());
        assert_eq!(place_tags(&[standing], &camera(), 1280.0, 720.0).len(), 1);
    }

    #[test]
    fn a_score_line_goes_under_the_name() {
        let tags = place_tags(
            &[tagged(
                EntityKind::Player,
                Vec3::new(0.0, 0.0, 5.0),
                "Bob\n12 Kills",
            )],
            &camera(),
            1280.0,
            720.0,
        );
        assert_eq!(tags.len(), 2);
        assert_eq!(&*tags[0].text, "12 Kills");
        assert_eq!(&*tags[1].text, "Bob");
        // The name is a line and 15 % higher up the screen than the score.
        let lift = tags[0].anchor[1] - tags[1].anchor[1];
        assert!((lift - FONT_HEIGHT * 1.15 * tags[0].scale).abs() < 1e-3);
    }

    #[test]
    fn the_tag_of_an_armour_stand_follows_its_size() {
        let tag_y = |flags: u8| {
            let mut stand = tagged(EntityKind::ArmorStand, Vec3::new(0.0, 0.0, 5.0), "Shop");
            let meta = umicraft_game::entity::meta::ArmorStandMeta {
                flags,
                ..Default::default()
            };
            stand.meta.variant = Variant::ArmorStand(meta);
            place_tags(&[stand], &camera(), 1280.0, 720.0)[0].anchor[1]
        };
        // Lower on the screen is a larger y: a full stand (1.975 + 0.5), a
        // small one (half the height lower) and a marker (0 + 0.5).
        let (full, small, marker) = (tag_y(0), tag_y(1), tag_y(16));
        assert!(full < small && small < marker, "{full} {small} {marker}");
    }

    #[test]
    fn an_entity_without_a_tag_has_none() {
        let mut entity = tagged(EntityKind::Player, Vec3::new(0.0, 0.0, 5.0), "Bob");
        entity.name_tag = None;
        assert!(place_tags(&[entity], &camera(), 1280.0, 720.0).is_empty());
    }

    #[test]
    fn formatting_codes_split_the_text_into_coloured_runs() {
        let runs = format_runs("§c[R] §rBob§7!");
        let texts: Vec<_> = runs.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(texts, ["[R] ", "Bob", "!"]);
        assert_eq!(runs[0].1, [1.0, 85.0 / 255.0, 85.0 / 255.0, 1.0]);
        assert_eq!(runs[1].1, WHITE);
        assert_eq!(runs[2].1[0], 170.0 / 255.0);
    }

    #[test]
    fn style_codes_and_a_dangling_marker_are_dropped() {
        let runs = format_runs("§lBold§");
        assert_eq!(runs, vec![("Bold".to_owned(), WHITE)]);
        assert!(format_runs("").is_empty());
    }
}

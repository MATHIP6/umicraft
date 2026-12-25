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

use std::sync::Arc;
use std::time::Instant;

use glam::{Vec3, Vec4};
use umicraft_game::entity::meta::Variant;
use umicraft_game::entity::{EntityKind, EntityRenderSnapshot};
use umicraft_game::hud::team_names::SCORE_LABEL_RANGE_SQ;
use umicraft_render::{Camera, Nametag};
use umicraft_ui::legacy_text::parse_legacy;
use umicraft_ui::styled_text::{draw_styled, obfuscation_tick, styled_width};
use umicraft_ui::{Color, DrawList, FontAtlas, Rect};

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
    place_tags_into(entities, camera, width, height, &mut out);
    out
}

/// Projects visible entity nametags into a reusable `out` buffer without
/// allocating intermediate per-entity `Vec`s.
pub fn place_tags_into(
    entities: &[EntityRenderSnapshot],
    camera: &Camera,
    width: f32,
    height: f32,
    out: &mut Vec<PlacedTag>,
) {
    out.clear();
    let view_projection = camera.view_projection_from(camera.render_origin());
    let eye = camera.relative_eye();
    let forward = camera.forward();
    let up = camera.horizontal_right().cross(forward);
    for entity in entities {
        let Some(text) = entity.name_tag.as_ref() else {
            continue;
        };
        let sneaking = entity.kind == EntityKind::Player && entity.flags.is_sneaking();
        let range = if sneaking { SNEAK_TAG_RANGE } else { TAG_RANGE };
        if entity.position.distance(eye) >= range {
            continue;
        }
        // `renderName` lowers the label of a child by half its height.
        let (body, child) = hitbox(entity);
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
        let scale = (top[1] - above[1]).abs();
        if scale <= 0.0 {
            continue;
        }
        let placed = |text: Arc<str>, anchor: [f32; 2]| PlacedTag {
            text,
            anchor,
            scale,
            depth,
            sneaking,
        };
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
                    [top[0], top[1] - FONT_HEIGHT * 1.15 * scale],
                ));
            }
            None => {
                out.push(placed(Arc::clone(text), top));
            }
        }
    }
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
    draw_tags_into(font, tags, &mut out);
    out
}

/// Draws `tags` into a reusable `out` buffer, retaining `Vec<Nametag>` capacity.
pub fn draw_tags_into(font: &FontAtlas, tags: &[PlacedTag], out: &mut Vec<Nametag>) {
    out.clear();
    out.reserve(tags.len());
    let tick = obfuscation_tick(Instant::now());
    for tag in tags {
        let faint = parse_legacy(&tag.text, [1.0, 1.0, 1.0, FAINT_ALPHA]);
        let width = styled_width(font, &faint, tag.scale);
        let [cx, top] = tag.anchor;
        let left = cx - width / 2.0;
        let mut backdrop = DrawList::new();
        backdrop.rect(
            Rect::new(
                left - tag.scale,
                top - tag.scale,
                width + 2.0 * tag.scale,
                FONT_HEIGHT * tag.scale,
            ),
            BOX_COLOR,
        );
        let at = [left, top];
        draw_styled(&mut backdrop, font, at, &faint, tag.scale, false, tick);
        let mut full = DrawList::new();
        let (always, tested) = if tag.sneaking {
            (DrawList::new(), backdrop)
        } else {
            let opaque = parse_legacy(&tag.text, WHITE);
            draw_styled(&mut full, font, at, &opaque, tag.scale, false, tick);
            (backdrop, full)
        };
        out.push(Nametag {
            always,
            tested,
            depth: tag.depth,
        });
    }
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
        }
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

    /// Regression: only the colour codes were honoured, `§k` to `§o` were
    /// dropped.
    #[test]
    fn a_tag_wears_the_styles_of_its_codes_and_its_box_fits_the_bold_text() {
        let font = FontAtlas::fallback();
        let commands = |text: &str| {
            let tag = PlacedTag {
                text: Arc::from(text),
                ..placed(false)
            };
            let [tag] = &draw_tags(&font, &[tag])[..] else {
                panic!("one tag");
            };
            (
                tag.always.commands().to_vec(),
                tag.tested.commands().to_vec(),
            )
        };
        let box_width = |commands: &[umicraft_ui::DrawCommand]| match &commands[0] {
            umicraft_ui::DrawCommand::Rect { rect, .. } => rect.width,
            other => panic!("the box comes first, got {other:?}"),
        };
        let (plain_box, plain) = commands("§cBob");
        let (bold_box, bold) = commands("§c§lBob");
        assert_eq!((plain.len(), bold.len()), (1, 6), "each glyph twice");
        // Three glyphs, one unit wider each, at scale 2.
        assert_eq!(box_width(&bold_box), box_width(&plain_box) + 6.0);
        let (_, struck) = commands("§mBob");
        assert_eq!(struck.len(), 2, "the text and its line");
    }
}

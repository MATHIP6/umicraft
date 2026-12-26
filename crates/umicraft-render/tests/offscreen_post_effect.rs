// SPDX-License-Identifier: MIT OR Apache-2.0

//! Opt-in offscreen test of the post effects: an original effect changes the
//! game and not the HUD, keeps the picture upright, and a broken one is an
//! error that leaves the game as it is. Outlined players show through walls.
//!
//! Run with `cargo test -p umicraft-render --test offscreen_post_effect -- --ignored
//! --test-threads=1`.

use std::sync::Arc;

use glam::Vec3;
use umicraft_mesh::{mesh_chunk, ChunkSnapshot};
use umicraft_render::{Camera, EntityVertex, Overlay, PostEffect, PostError, PostFiles, Renderer};
use umicraft_world::{BlockState, ChunkColumn, ChunkPos};

const SIZE: u32 = 96;

const CHAIN: &str = r#"{"targets":["swap"],"passes":[
    {"name":"scale","intarget":"minecraft:main","outtarget":"swap",
     "uniforms":[{"name":"Amount","values":[0.5]}]},
    {"name":"scale","intarget":"swap","outtarget":"minecraft:main"}]}"#;

/// Two passes over the silhouettes.
const OUTLINES: &str = r#"{"targets":["swap","final"],"passes":[
    {"name":"scale","intarget":"final","outtarget":"swap"},
    {"name":"scale","intarget":"swap","outtarget":"final"}]}"#;

const PROGRAM: &str = r#"{"vertex":"full","fragment":"scale",
    "uniforms":[{"name":"Amount","values":[1.0]}]}"#;

const VERTEX: &str = "#version 120\nattribute vec4 Position;\nuniform mat4 ProjMat;\n\
    uniform vec2 OutSize;\nvarying vec2 at;\nvoid main() {\n\
    gl_Position = ProjMat * vec4(Position.xy, 0.0, 1.0);\n\
    at = Position.xy / OutSize;\nat.y = 1.0 - at.y;\n}\n";

/// Darkens by `Amount`, and blackens the top quarter.
const FRAGMENT: &str = "#version 120\nuniform sampler2D DiffuseSampler;\n\
    uniform float Amount;\nvarying vec2 at;\nvoid main() {\n\
    vec3 color = texture2D(DiffuseSampler, at).rgb * Amount;\n\
    if (at.y > 0.75) color = vec3(0.0);\n\
    gl_FragColor = vec4(color, 1.0);\n}\n";

struct Files {
    fragment: &'static str,
}

impl PostFiles for Files {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let text = match path.strip_prefix("assets/minecraft/shaders/")? {
            "post/test.json" => CHAIN,
            "post/outline.json" => OUTLINES,
            "program/scale.json" => PROGRAM,
            "program/full.vsh" => VERTEX,
            "program/scale.fsh" => self.fragment,
            _ => return None,
        };
        Some(text.as_bytes().to_vec())
    }

    fn image(&self, _path: &str) -> Option<(Vec<u8>, u32, u32)> {
        None
    }
}

fn effect(fragment: &'static str) -> PostEffect {
    PostEffect::load("test", &Files { fragment }).expect("the effect")
}

/// A renderer over a stone floor, the sky above it.
fn renderer() -> Renderer {
    let mut renderer = Renderer::new_offscreen(SIZE, SIZE).expect("offscreen renderer");
    let pos = ChunkPos::new(0, 0);
    let mut column = ChunkColumn::new(pos);
    for z in 0..16 {
        for x in 0..16 {
            column.set_block(x, 60, z, BlockState::new(1, 0));
        }
    }
    let snapshot = ChunkSnapshot::from_columns(pos, [Arc::new(column)]);
    renderer.upload_mesh(pos, &mesh_chunk(pos, &snapshot));
    renderer
}

fn camera(width: u32, height: u32) -> Camera {
    let mut camera = Camera::new(Vec3::new(8.0, 64.0, 20.0), 0.0, -0.4);
    camera.set_aspect(width, height);
    camera
}

fn draw(renderer: &mut Renderer) -> Vec<u8> {
    let (width, height) = renderer.size();
    let camera = camera(width, height);
    renderer
        .render(&camera, &Overlay::new(width, height))
        .expect("render");
    renderer.read_pixels().expect("pixels").rgba
}

/// The colour of the pixel at `(x, y)` of a picture `width` wide.
fn pixel(picture: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * width + x) * 4) as usize;
    [picture[at], picture[at + 1], picture[at + 2]]
}

#[test]
#[ignore = "needs a GPU adapter"]
fn an_effect_darkens_the_game_and_keeps_it_upright() {
    let mut renderer = renderer();
    let plain = draw(&mut renderer);
    renderer
        .set_post_effect(Some(&effect(FRAGMENT)))
        .expect("the effect");
    for (width, height) in [(SIZE, SIZE), (SIZE * 2, SIZE)] {
        renderer.resize(width, height);
        renderer.set_post_effect(None).expect("no effect");
        let before = draw(&mut renderer);
        renderer
            .set_post_effect(Some(&effect(FRAGMENT)))
            .expect("the effect");
        let after = draw(&mut renderer);
        assert_eq!(
            pixel(&after, width, width / 2, 4),
            [0; 3],
            "the top is black"
        );
        for y in [height / 2, height - 4] {
            let (was, is) = (
                pixel(&before, width, width / 2, y),
                pixel(&after, width, width / 2, y),
            );
            for (was, is) in was.into_iter().zip(is) {
                assert!(
                    (i32::from(was) / 2 - i32::from(is)).abs() <= 1,
                    "{was} {is}"
                );
            }
        }
    }
    renderer.resize(SIZE, SIZE);
    renderer.set_post_effect(None).expect("no effect");
    assert_eq!(draw(&mut renderer), plain);
}

#[test]
#[ignore = "needs a GPU adapter"]
fn an_effect_follows_a_change_of_the_window() {
    let mut renderer = renderer();
    renderer
        .set_post_effect(Some(&effect(FRAGMENT)))
        .expect("the effect");
    renderer.resize(SIZE * 2, SIZE);
    let resized = draw(&mut renderer);
    renderer
        .set_post_effect(Some(&effect(FRAGMENT)))
        .expect("the effect");
    assert_eq!(draw(&mut renderer), resized);
}

#[test]
#[ignore = "needs a GPU adapter"]
fn a_broken_effect_leaves_the_game_as_it_is() {
    let mut renderer = renderer();
    let plain = draw(&mut renderer);
    let error = renderer.set_post_effect(Some(&effect("void main() { nope(); }")));
    assert!(matches!(error, Err(PostError::Program { .. })));
    assert_eq!(draw(&mut renderer), plain);
}

/// Copies the picture, its opacity too.
const COPY: &str = "#version 120\nuniform sampler2D DiffuseSampler;\nvarying vec2 at;\n\
    void main() { gl_FragColor = texture2D(DiffuseSampler, at); }\n";

#[test]
#[ignore = "needs a GPU adapter"]
fn a_silhouette_shows_through_the_floor_and_only_there() {
    let mut renderer = renderer();
    let plain = draw(&mut renderer);
    // A red triangle under the floor, above the middle of the picture's bottom.
    let texture = renderer.create_entity_texture(&[255; 4], 1, 1);
    // The entities are placed from the origin of the frame.
    let origin = camera(SIZE, SIZE).render_origin().as_vec3();
    let corner = |x: f32, z: f32| EntityVertex {
        position: (Vec3::new(x, 58.0, z) - origin).to_array(),
        normal: [0.0, 1.0, 0.0],
        uv: [0.0; 2],
        light: 0x00_00FF,
    };
    let triangle = [corner(6.0, 14.0), corner(10.0, 14.0), corner(8.0, 9.0)];
    renderer.upload_outlined_entities(&[(&triangle, texture.bind_group())]);
    assert_eq!(draw(&mut renderer), plain, "nothing without the effect");

    let files = Files { fragment: COPY };
    let outline = PostEffect::load("outline", &files).expect("the effect");
    renderer
        .set_outline_effect(Some(&outline))
        .expect("the effect");
    let outlined = draw(&mut renderer);
    let changed: Vec<_> = (0..SIZE * SIZE)
        .map(|index| (index % SIZE, index / SIZE))
        .filter(|&(x, y)| pixel(&outlined, SIZE, x, y) != pixel(&plain, SIZE, x, y))
        .collect();
    assert!(changed.len() > 20, "{}", changed.len());
    for &(x, y) in &changed {
        assert_eq!(pixel(&outlined, SIZE, x, y), [255, 0, 0]);
        assert!(y > SIZE / 2, "the floor is in the lower half: {y}");
    }
    renderer.clear_entities();
    assert_eq!(draw(&mut renderer), plain);

    // An effect without the target of the silhouettes is refused.
    let error = renderer.set_outline_effect(Some(&effect(COPY)));
    assert!(matches!(error, Err(PostError::UnknownTarget(_))));
}

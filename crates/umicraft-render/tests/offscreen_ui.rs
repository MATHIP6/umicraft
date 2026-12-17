// SPDX-License-Identifier: MIT OR Apache-2.0

//! Opt-in offscreen tests: a synthetic UI draw list renders on top of terrain
//! and the M3 debug overlay without breaking either of them, and a synthetic
//! block texture array replaces the procedural fallback with alpha cutout.
//!
//! Run with `cargo test -p umicraft-render --test offscreen_ui -- --ignored`
//! on a machine with a wgpu adapter.

use umicraft_mesh::{Mesh, Vertex, VertexLight};
use umicraft_render::{
    fallback_atlas, BlockAtlasError, Camera, FontAtlasError, Image, NoIcons, Overlay, Renderer,
};
use umicraft_ui::{DrawList, Rect, TextStyle};
use umicraft_world::ChunkPos;

const WIDTH: u32 = 128;
const HEIGHT: u32 = 96;

/// One large quad in front of the default camera, with the fallback layer 0
/// texture. This stands in for a chunk mesh so the test needs no world data.
fn terrain_quad() -> Mesh {
    let normal = [0.0, 0.0, 1.0];
    let vertex = |x: f32, y: f32, uv: [f32; 2]| Vertex {
        position: [x, y, -5.0],
        normal,
        uv,
        layer: 0,
        light: VertexLight::DAY.pack(),
        tint: umicraft_mesh::tint::WHITE,
    };
    Mesh {
        vertices: vec![
            vertex(-2.0, 78.5, [0.0, 1.0]),
            vertex(2.0, 78.5, [1.0, 1.0]),
            vertex(2.0, 81.5, [1.0, 0.0]),
            vertex(-2.0, 81.5, [0.0, 0.0]),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Mesh::default()
    }
}

fn center_pixel(image: &Image) -> [u8; 3] {
    let index = ((image.height / 2 * image.width + image.width / 2) * 4) as usize;
    [
        image.rgba[index],
        image.rgba[index + 1],
        image.rgba[index + 2],
    ]
}

fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let index = ((y * image.width + x) * 4) as usize;
    [
        image.rgba[index],
        image.rgba[index + 1],
        image.rgba[index + 2],
        image.rgba[index + 3],
    ]
}

/// Layer-major RGBA8 for a 2×2, 3-layer synthetic atlas (48 bytes). Layer 0
/// is transparent on its left texel column and opaque red on the right; layers
/// 1 and 2 are opaque green and blue.
fn synthetic_atlas() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(48);
    for _ in 0..2 {
        pixels.extend_from_slice(&[255, 0, 0, 0]);
        pixels.extend_from_slice(&[255, 0, 0, 255]);
    }
    pixels.extend_from_slice(&[0, 255, 0, 255].repeat(4));
    pixels.extend_from_slice(&[0, 0, 255, 255].repeat(4));
    pixels
}

#[test]
#[ignore = "requires a GPU adapter"]
fn ui_draw_list_renders_over_terrain_and_the_debug_overlay() {
    let (width, height) = (WIDTH, HEIGHT);
    let mut renderer = Renderer::new_offscreen(width, height).expect("offscreen renderer");
    renderer.upload_mesh(ChunkPos::new(0, 0), &terrain_quad());
    let mut camera = Camera::default();
    camera.set_aspect(width, height);

    // Baseline: terrain only.
    let empty = Overlay::new(width, height);
    renderer.render(&camera, &empty).expect("render terrain");
    let terrain_only = renderer.read_pixels().expect("read terrain");
    let sky = &terrain_only.rgba[..3];
    assert!(
        center_pixel(&terrain_only) != sky,
        "the synthetic quad must cover the centre pixel"
    );

    // M3 path: the debug overlay still draws through Overlay::text.
    let mut hud = Overlay::new(width, height);
    hud.rect(0.0, 0.0, width as f32, 12.0, [0.0, 0.0, 0.0, 1.0]);
    hud.text(2.0, 2.0, 1.0, [1.0; 4], "HUD");
    renderer.render(&camera, &hud).expect("render hud");
    let with_hud = renderer.read_pixels().expect("read hud");
    assert_ne!(with_hud.rgba, terrain_only.rgba, "the HUD must be visible");

    // M4 path: upload the fallback atlas and draw a synthetic UI frame.
    let atlas = fallback_atlas();
    renderer
        .set_font_atlas(&atlas)
        .expect("upload fallback atlas");
    let mut list = DrawList::new();
    list.rect(Rect::new(20.0, 30.0, 60.0, 40.0), [0.8, 0.1, 0.1, 1.0]);
    list.push_clip(Rect::new(20.0, 30.0, 60.0, 20.0));
    list.text([24.0, 34.0], "UI PASS", TextStyle::new(1.5, [1.0; 4]));
    list.pop_clip();
    renderer
        .render_with_ui(&camera, &hud, &list, &mut NoIcons)
        .expect("render ui");
    let with_ui = renderer.read_pixels().expect("read ui");
    assert_ne!(
        with_ui.rgba, with_hud.rgba,
        "the UI pass must change the screenshot"
    );

    // A malformed atlas is rejected before it reaches wgpu validation.
    let mut broken = fallback_atlas();
    broken.pixels.pop();
    assert!(matches!(
        renderer.set_font_atlas(&broken),
        Err(FontAtlasError::PixelCount { .. })
    ));

    // Rendering without the UI must not keep stale UI geometry.
    renderer.render(&camera, &hud).expect("render hud again");
    let without_ui = renderer.read_pixels().expect("read hud again");
    assert_eq!(without_ui.rgba, with_hud.rgba);
}

#[test]
#[ignore = "requires a GPU adapter"]
fn the_procedural_array_can_be_bound_again_after_an_atlas() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    renderer.upload_mesh(ChunkPos::new(0, 0), &terrain_quad());
    let mut camera = Camera::default();
    camera.set_aspect(WIDTH, HEIGHT);
    let empty = Overlay::new(WIDTH, HEIGHT);
    let centre = |renderer: &mut Renderer| {
        renderer.render(&camera, &empty).expect("render");
        let image = renderer.read_pixels().expect("read");
        pixel(&image, WIDTH / 2, HEIGHT / 2)
    };

    let procedural = centre(&mut renderer);
    renderer
        .set_block_atlas(2, 2, 1, &[0u8, 0, 255, 255].repeat(4))
        .expect("upload a blue atlas");
    assert_ne!(centre(&mut renderer), procedural, "the atlas is sampled");

    renderer.use_procedural_blocks();
    assert_eq!(
        centre(&mut renderer),
        procedural,
        "the procedural array is sampled again"
    );
}

#[test]
#[ignore = "requires a GPU adapter"]
fn block_atlas_upload_replaces_the_terrain_array() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    renderer.upload_mesh(ChunkPos::new(0, 0), &terrain_quad());
    let mut camera = Camera::default();
    camera.set_aspect(WIDTH, HEIGHT);
    let empty = Overlay::new(WIDTH, HEIGHT);

    // A 2×2, 3-layer array proves the real size and layer count are used
    // rather than the 19-layer, 16×16 fallback constants.
    renderer
        .set_block_atlas(2, 2, 3, &synthetic_atlas())
        .expect("upload synthetic atlas");
    renderer.render(&camera, &empty).expect("render atlas");
    let image = renderer.read_pixels().expect("read atlas");
    assert_eq!((image.width, image.height), (WIDTH, HEIGHT));
    assert_eq!(image.rgba.len(), (WIDTH * HEIGHT * 4) as usize);

    // The quad spans NDC x = ±0.43 at z = −5, so its texture columns land
    // near x = 48 (left texel, transparent) and x = 80 (right texel, red),
    // with the quad edge around x = 36.
    let opaque = pixel(&image, 80, HEIGHT / 2);
    assert!(
        opaque[0] > 150 && opaque[1] < 60 && opaque[2] < 60,
        "the opaque half must sample the red layer: {opaque:?}"
    );

    // The sky is a vertical gradient after M6, so a top-left pixel is not a
    // valid reference for a pixel near the centre. Render the same frame
    // without the quad and compare the exact screen position instead.
    let cutout = pixel(&image, 48, HEIGHT / 2);
    renderer.upload_mesh(ChunkPos::new(0, 0), &Mesh::default());
    renderer
        .render(&camera, &empty)
        .expect("render sky reference");
    let sky_only = renderer.read_pixels().expect("read sky reference");
    assert_eq!(
        cutout,
        pixel(&sky_only, 48, HEIGHT / 2),
        "alpha cutout must discard the transparent half"
    );
    renderer.upload_mesh(ChunkPos::new(0, 0), &terrain_quad());

    // A second upload replaces the array instead of appending to it.
    renderer
        .set_block_atlas(2, 2, 1, &[0u8, 0, 255, 255].repeat(4))
        .expect("replace the atlas");
    renderer
        .render(&camera, &empty)
        .expect("render replacement");
    let replaced = renderer.read_pixels().expect("read replacement");
    let center = pixel(&replaced, WIDTH / 2, HEIGHT / 2);
    assert!(
        center[2] > 150 && center[0] < 60 && center[1] < 60,
        "the replacement layer must be sampled: {center:?}"
    );
}

#[test]
#[ignore = "requires a GPU adapter"]
fn a_rejected_block_atlas_keeps_the_fallback_array_bound() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    renderer.upload_mesh(ChunkPos::new(0, 0), &terrain_quad());
    let mut camera = Camera::default();
    camera.set_aspect(WIDTH, HEIGHT);
    let empty = Overlay::new(WIDTH, HEIGHT);

    renderer.render(&camera, &empty).expect("render fallback");
    let fallback = renderer.read_pixels().expect("read fallback");
    assert_ne!(
        pixel(&fallback, WIDTH / 2, HEIGHT / 2),
        pixel(&fallback, 0, 0),
        "the fallback layer 0 must cover the centre"
    );

    // A short buffer and an empty array are rejected before the GPU is touched.
    assert_eq!(
        renderer.set_block_atlas(2, 2, 3, &[0; 3]),
        Err(BlockAtlasError::PixelCount {
            width: 2,
            height: 2,
            layers: 3,
            expected: 48,
            actual: 3,
        })
    );
    assert_eq!(
        renderer.set_block_atlas(2, 2, 0, &[]),
        Err(BlockAtlasError::EmptySize)
    );

    // The fallback array and its bind group are still bound: the frame is
    // pixel-identical to the baseline render.
    renderer
        .render(&camera, &empty)
        .expect("render fallback again");
    let after = renderer.read_pixels().expect("read fallback again");
    assert_eq!(
        after.rgba, fallback.rgba,
        "a rejected upload must leave the fallback frame untouched"
    );
}

#[test]
#[ignore = "requires a GPU adapter"]
fn brand_text_and_rounded_rects_render_through_their_own_pipelines() {
    use umicraft_ui::brand_font::{rasterize, BRAND_PIXEL_SIZE};
    use umicraft_ui::FontFace;

    let ttf = include_bytes!("../../umicraft-assets/client-pack/umicraft/font/Inter-SemiBold.ttf");
    let brand = rasterize(ttf, BRAND_PIXEL_SIZE).expect("brand font");
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    let mut camera = Camera::default();
    camera.set_aspect(WIDTH, HEIGHT);
    let hud = Overlay::new(WIDTH, HEIGHT);

    let mut list = DrawList::new();
    list.rounded_rect(Rect::new(8.0, 8.0, 100.0, 40.0), 12.0, [0.9, 0.2, 0.2, 1.0]);
    let style = TextStyle::new(24.0 / BRAND_PIXEL_SIZE, [1.0; 4]).with_face(FontFace::Brand);
    list.text([16.0, 14.0], "Umicraft", style);

    // Without the brand font the text falls back to the game font.
    renderer
        .render_with_ui(&camera, &hud, &list, &mut NoIcons)
        .expect("render without brand font");
    let fallback = renderer.read_pixels().expect("read fallback");

    renderer.set_brand_font(&brand).expect("upload brand font");
    renderer
        .render_with_ui(&camera, &hud, &list, &mut NoIcons)
        .expect("render with brand font");
    let smooth = renderer.read_pixels().expect("read brand");
    assert_ne!(smooth.rgba, fallback.rgba, "the brand face must be drawn");

    // The rounded corner leaves the background visible; the body is the fill.
    let corner = pixel(&smooth, 8, 8);
    assert!(corner[0] < 200 && corner[2] > 200, "corner {corner:?}");
    let body = pixel(&smooth, 60, 46);
    assert!(body[0] >= 225 && body[1] <= 55, "body {body:?}");
}

/// A pack's crosshair cell holds transparent white texels. The inverting blend
/// ignores alpha, so without the alpha test of the reference (`alphaFunc(GREATER,
/// 0.1)`) they invert the scene like the opaque cross does.
#[test]
#[ignore = "requires a GPU adapter"]
fn the_inverted_crosshair_skips_transparent_texels() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    let mut camera = Camera::default();
    camera.set_aspect(WIDTH, HEIGHT);
    let hud = Overlay::new(WIDTH, HEIGHT);
    // Two texels: transparent white on the left, opaque white on the right.
    renderer
        .set_gui_atlas(2, 1, &[255, 255, 255, 0, 255, 255, 255, 255])
        .expect("gui atlas");

    renderer
        .render_with_ui(&camera, &hud, &DrawList::new(), &mut NoIcons)
        .expect("render the scene");
    let scene = renderer.read_pixels().expect("read the scene");

    let mut list = DrawList::new();
    list.image_inverted([0.0, 0.0, 0.5, 1.0], Rect::new(8.0, 8.0, 32.0, 32.0));
    list.image_inverted([0.5, 0.0, 1.0, 1.0], Rect::new(60.0, 8.0, 32.0, 32.0));
    renderer
        .render_with_ui(&camera, &hud, &list, &mut NoIcons)
        .expect("render the crosshair");
    let drawn = renderer.read_pixels().expect("read the crosshair");

    assert_eq!(
        pixel(&drawn, 24, 24),
        pixel(&scene, 24, 24),
        "a transparent texel must leave the scene untouched"
    );
    let (before, after) = (pixel(&scene, 76, 24), pixel(&drawn, 76, 24));
    assert!(
        (0..3).all(|c| u16::from(before[c]) + u16::from(after[c]) >= 250),
        "an opaque white texel inverts the scene: {before:?} -> {after:?}"
    );
}

/// The GUI atlas or the glint of a resource pack may be larger than the
/// device takes. Creating such a texture is a wgpu validation error, which
/// stops the process: both uploads must refuse it first.
#[test]
#[ignore = "requires a GPU adapter"]
fn a_gui_atlas_or_glint_too_large_for_the_device_is_refused_before_the_gpu() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    let edge = renderer.max_texture_dimension() + 1;
    let pixels = vec![0_u8; edge as usize * 4];
    assert!(matches!(
        renderer.set_gui_atlas(edge, 1, &pixels),
        Err(BlockAtlasError::TooLarge { .. })
    ));
    assert_eq!(
        renderer.set_gui_atlas(2, 2, &[0; 4]),
        Err(BlockAtlasError::PixelCount {
            width: 2,
            height: 2,
            layers: 1,
            expected: 16,
            actual: 4
        })
    );
    renderer.set_glint_texture(edge, 1, &pixels);
    renderer.wait_idle();
    // The renderer still draws.
    let mut camera = Camera::default();
    camera.set_aspect(WIDTH, HEIGHT);
    renderer
        .render(&camera, &Overlay::new(WIDTH, HEIGHT))
        .expect("render");
}

#[test]
#[ignore = "requires a GPU adapter"]
fn an_inline_glyph_draws_its_cell_untinted_over_the_text() {
    use umicraft_ui::{InlineGlyphs, InlineImage, InlineSet};

    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    let camera = Camera::default();
    let hud = Overlay::new(WIDTH, HEIGHT);
    let atlas = fallback_atlas();
    renderer
        .set_font_atlas(&atlas)
        .expect("upload fallback atlas");
    // An 8 × 4 image of two 4-pixel cells: green, then blue.
    let mut rgba = Vec::new();
    for _ in 0..4 {
        rgba.extend_from_slice(&[0, 255, 0, 255].repeat(4));
        rgba.extend_from_slice(&[0, 0, 255, 255].repeat(4));
    }
    renderer.set_inline_glyph_images(&[vec![(8, 4, rgba.as_slice())]]);
    // The renderer's copy of the atlas shares the sets.
    atlas.set_inline_glyphs(InlineGlyphs::new(vec![InlineSet::new(
        '\u{EEEE}',
        vec![InlineImage {
            width: 8,
            height: 4,
            cell: 4,
            glyph: 4,
        }],
        [("😀", 1)],
        (8.0, 9.0, [0.0, 0.0]),
    )]));
    let mut list = DrawList::new();
    // Red text: the glyph keeps its own colour.
    list.text(
        [10.0, 10.0],
        "\u{EEEE}😀",
        TextStyle::new(4.0, [1.0, 0.0, 0.0, 1.0]),
    );
    renderer
        .render_with_ui(&camera, &hud, &list, &mut NoIcons)
        .expect("render ui");
    let image = renderer.read_pixels().expect("read ui");
    // The glyph is 8 units at scale 4: 32 pixels from (10, 10).
    assert_eq!(pixel(&image, 26, 26), [0, 0, 255, 255]);
    assert_ne!(pixel(&image, 50, 26)[..3], [0, 0, 255]);
}

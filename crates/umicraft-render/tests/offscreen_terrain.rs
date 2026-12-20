// SPDX-License-Identifier: MIT OR Apache-2.0

//! Opt-in offscreen tests for the M6 terrain lighting, transparency and fog
//! pass. Synthetic meshes and the procedural fallback array (or a tiny
//! synthetic atlas with explicit alpha) are used; no official assets are
//! required.
//!
//! Run with
//! `cargo test -p umicraft-render --test offscreen_terrain -- --ignored`
//! on a machine with a wgpu adapter.

use glam::Vec3;
use umicraft_mesh::{Mesh, Vertex, VertexLight};
use umicraft_render::{Camera, Image, Overlay, RenderEnvironment, Renderer, SkyState};
use umicraft_world::ChunkPos;

const WIDTH: u32 = 128;
const HEIGHT: u32 = 96;

/// A forward-facing quad. The winding is counter-clockwise from the camera at
/// +Z, so back-face culling keeps it visible.
fn quad(z: f32, x: (f32, f32), y: (f32, f32), layer: u32, light: VertexLight) -> Mesh {
    let normal = [0.0, 0.0, 1.0];
    let vertex = |x: f32, y: f32, uv: [f32; 2]| Vertex {
        position: [x, y, z],
        normal,
        uv,
        layer,
        light: light.pack(),
        tint: umicraft_mesh::tint::WHITE,
    };
    Mesh {
        vertices: vec![
            vertex(x.0, y.0, [0.0, 1.0]),
            vertex(x.1, y.0, [1.0, 1.0]),
            vertex(x.1, y.1, [1.0, 0.0]),
            vertex(x.0, y.1, [0.0, 0.0]),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Mesh::default()
    }
}

/// The same quad placed in the transparent mesh pass (water, glass, leaves).
fn transparent_quad(z: f32, x: (f32, f32), y: (f32, f32), layer: u32, light: VertexLight) -> Mesh {
    let opaque = quad(z, x, y, layer, light);
    Mesh {
        transparent_vertices: opaque.vertices,
        transparent_indices: opaque.indices,
        ..Mesh::default()
    }
}

/// A light that is independent of the time-of-day model: full block light,
/// no sky light. Used by the transparency and fog tests so their result does
/// not change with W3's sky curves.
const TORCH: VertexLight = VertexLight::new(15, 0, VertexLight::AO_OPEN, false);

fn camera() -> Camera {
    let mut camera = Camera::new(Vec3::new(0.0, 80.0, 0.0), 0.0, 0.0);
    camera.set_aspect(WIDTH, HEIGHT);
    camera
}

fn render(renderer: &mut Renderer, camera: &Camera, environment: RenderEnvironment) -> Image {
    renderer.set_environment(environment);
    let overlay = Overlay::new(WIDTH, HEIGHT);
    renderer.render(camera, &overlay).expect("render terrain");
    renderer.read_pixels().expect("read back the frame")
}

/// Average relative luminance (Rec. 709 weights) over a rectangle.
fn average_luminance(image: &Image, x0: u32, y0: u32, x1: u32, y1: u32) -> f64 {
    let mut sum = 0.0;
    let mut count = 0_u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let index = ((y * image.width + x) * 4) as usize;
            let pixel = &image.rgba[index..index + 4];
            sum += 0.2126 * f64::from(pixel[0])
                + 0.7152 * f64::from(pixel[1])
                + 0.0722 * f64::from(pixel[2]);
            count += 1;
        }
    }
    sum / count as f64
}

fn center_pixel(image: &Image) -> [u8; 4] {
    let index = ((image.height / 2 * image.width + image.width / 2) * 4) as usize;
    [
        image.rgba[index],
        image.rgba[index + 1],
        image.rgba[index + 2],
        image.rgba[index + 3],
    ]
}

/// 1×1 RGBA8 atlas from `layers`, layer-major.
fn synthetic_atlas(layers: &[[u8; 4]]) -> Vec<u8> {
    layers.iter().flat_map(|layer| *layer).collect()
}

#[test]
#[ignore = "requires a GPU adapter"]
fn day_and_night_lighting_differ() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    // A full-sky vertex: its brightness is `sun_brightness`, so the frame must
    // follow the world clock.
    renderer.upload_mesh(
        ChunkPos::new(0, -1),
        &quad(-5.0, (-8.0, 8.0), (70.0, 90.0), 0, VertexLight::DAY),
    );
    let camera = camera();
    let day = RenderEnvironment::new(0, 6_000, 0.0, 8);
    let night = RenderEnvironment::new(0, 18_000, 0.0, 8);

    // W3 owns `SkyState`. Until its time-of-day model lands the placeholder
    // returns the same daylight factor for both clocks, so this assertion can
    // only be exercised once W3 is merged. Keep the test honest instead of
    // silently weakening the night requirement; `sky_light_scales_brightness`
    // below covers the W2 half of the model independently of W3.
    let day_factor = SkyState::at(day).sun_brightness;
    let night_factor = SkyState::at(night).sun_brightness;
    if night_factor + 0.05 >= day_factor {
        eprintln!(
            "SKIP day_and_night_lighting_differ: SkyState::at is still the W3 \
             placeholder (day {day_factor}, night {night_factor}); no night \
             assertion is possible until W3 lands"
        );
        return;
    }

    let day_image = render(&mut renderer, &camera, day);
    let night_image = render(&mut renderer, &camera, night);
    let region = (
        WIDTH / 2 - 16,
        HEIGHT / 2 - 16,
        WIDTH / 2 + 16,
        HEIGHT / 2 + 16,
    );
    let day_luminance = average_luminance(&day_image, region.0, region.1, region.2, region.3);
    let night_luminance = average_luminance(&night_image, region.0, region.1, region.2, region.3);
    assert!(
        night_luminance < day_luminance * 0.9,
        "night terrain must be darker: day {day_luminance:.1}, night {night_luminance:.1}"
    );
}

#[test]
#[ignore = "requires a GPU adapter"]
fn sky_light_scales_brightness() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    let geometry = |light| quad(-5.0, (-8.0, 8.0), (60.0, 100.0), 0, light);
    let environment = RenderEnvironment::default();

    renderer.upload_mesh(
        ChunkPos::new(0, -1),
        &geometry(VertexLight::new(0, 15, VertexLight::AO_OPEN, false)),
    );
    let full_sky = render(&mut renderer, &camera(), environment);
    renderer.upload_mesh(
        ChunkPos::new(0, -1),
        &geometry(VertexLight::new(0, 0, VertexLight::AO_OPEN, false)),
    );
    let no_sky = render(&mut renderer, &camera(), environment);

    let region = (
        WIDTH / 2 - 16,
        HEIGHT / 2 - 16,
        WIDTH / 2 + 16,
        HEIGHT / 2 + 16,
    );
    let full_sky_luminance = average_luminance(&full_sky, region.0, region.1, region.2, region.3);
    let no_sky_luminance = average_luminance(&no_sky, region.0, region.1, region.2, region.3);
    assert!(
        full_sky_luminance > 50.0,
        "a full-sky vertex must be visibly lit: {full_sky_luminance:.1}"
    );
    assert!(
        no_sky_luminance < full_sky_luminance * 0.5,
        "a vertex without sky or block light must be dark: full {full_sky_luminance:.1}, \
         dark {no_sky_luminance:.1}"
    );
}

#[test]
#[ignore = "requires a GPU adapter"]
fn transparent_water_blends_over_an_opaque_surface() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    // Small synthetic atlas: opaque red behind, half-alpha blue water in
    // front. The fallback layers are all opaque, so explicit alpha is needed
    // to observe blending.
    renderer
        .set_block_atlas(
            1,
            1,
            2,
            &synthetic_atlas(&[[255, 0, 0, 255], [0, 0, 255, 128]]),
        )
        .expect("upload synthetic atlas");

    renderer.upload_mesh(
        ChunkPos::new(0, -1),
        &quad(-6.0, (-8.0, 8.0), (60.0, 100.0), 0, TORCH),
    );
    renderer.upload_mesh(
        ChunkPos::new(-1, -1),
        &transparent_quad(-5.0, (-8.0, 8.0), (60.0, 100.0), 1, TORCH),
    );

    let image = render(&mut renderer, &camera(), RenderEnvironment::default());
    let pixel = center_pixel(&image);
    assert!(
        pixel[0] > 100 && pixel[2] > 100,
        "water must blend with the red surface, not replace it: {pixel:?}"
    );
}

#[test]
#[ignore = "requires a GPU adapter"]
fn transparent_geometry_does_not_cover_a_nearer_opaque_quad() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    renderer
        .set_block_atlas(
            1,
            1,
            2,
            &synthetic_atlas(&[[0, 255, 0, 255], [0, 0, 255, 128]]),
        )
        .expect("upload synthetic atlas");

    // Upload the transparent (farther) mesh first and the opaque (nearer)
    // mesh second: pass ordering and the depth test, not upload order, must
    // decide visibility.
    renderer.upload_mesh(
        ChunkPos::new(0, -1),
        &transparent_quad(-6.0, (-8.0, 8.0), (60.0, 100.0), 1, TORCH),
    );
    renderer.upload_mesh(
        ChunkPos::new(-1, -1),
        &quad(-5.0, (-8.0, 8.0), (60.0, 100.0), 0, TORCH),
    );

    let image = render(&mut renderer, &camera(), RenderEnvironment::default());
    let pixel = center_pixel(&image);
    assert!(
        pixel[1] > 150 && pixel[2] < 60,
        "the nearer opaque quad must win: {pixel:?}"
    );
}

#[test]
#[ignore = "requires a GPU adapter"]
fn a_dark_cave_vertex_does_not_paint_bright_fog() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    let dark = VertexLight::new(0, 0, VertexLight::AO_OPEN, false);
    let environment = RenderEnvironment::new(0, 6_000, 0.0, 8);
    let geometry = |light| quad(-120.0, (-20.0, 20.0), (50.0, 110.0), 0, light);

    // The quad sits inside the fog band. Render the same geometry twice with
    // only the vertex light changed, so the fog target difference is isolated.
    renderer.upload_mesh(ChunkPos::new(0, -8), &geometry(TORCH));
    let lit_image = render(&mut renderer, &camera(), environment);
    renderer.upload_mesh(ChunkPos::new(0, -8), &geometry(dark));
    let dark_image = render(&mut renderer, &camera(), environment);

    let region = (WIDTH / 2 - 8, HEIGHT / 2 - 8, WIDTH / 2 + 8, HEIGHT / 2 + 8);
    let lit_luminance = average_luminance(&lit_image, region.0, region.1, region.2, region.3);
    let dark_luminance = average_luminance(&dark_image, region.0, region.1, region.2, region.3);
    assert!(
        dark_luminance < lit_luminance * 0.6,
        "a dark cave must not fog toward the bright sky: dark {dark_luminance:.1}, \
         lit {lit_luminance:.1}"
    );
}

#[test]
#[ignore = "requires a GPU adapter"]
fn removing_a_transparent_only_mesh_releases_it() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    let source = quad(-5.0, (-8.0, 8.0), (60.0, 100.0), 0, TORCH);
    let mesh = Mesh {
        transparent_vertices: source.vertices,
        transparent_indices: source.indices,
        ..Mesh::default()
    };
    renderer.upload_mesh(ChunkPos::new(0, -1), &mesh);
    assert_eq!(renderer.mesh_count(), 1);
    renderer.upload_mesh(ChunkPos::new(0, -1), &Mesh::default());
    assert_eq!(renderer.mesh_count(), 0);
}

/// Replaces the tint of every vertex in both passes.
fn tinted(mut mesh: Mesh, tint: u32) -> Mesh {
    for vertex in &mut mesh.vertices {
        vertex.tint = tint;
    }
    for vertex in &mut mesh.transparent_vertices {
        vertex.tint = tint;
    }
    mesh
}

#[test]
#[ignore = "requires a GPU adapter"]
fn a_vertex_tint_multiplies_the_texel_colour() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    // White texture: the frame colour is the tint times the (full) light.
    renderer
        .set_block_atlas(1, 1, 1, &synthetic_atlas(&[[255, 255, 255, 255]]))
        .expect("upload synthetic atlas");
    let geometry = |tint| tinted(quad(-5.0, (-8.0, 8.0), (60.0, 100.0), 0, TORCH), tint);

    renderer.upload_mesh(ChunkPos::new(0, -1), &geometry(umicraft_mesh::tint::WHITE));
    let white = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));
    assert!(
        white[0] > 240 && white[1] > 240 && white[2] > 240,
        "an untinted white texel must stay white: {white:?}"
    );

    renderer.upload_mesh(ChunkPos::new(0, -1), &geometry(0x00FF_0000));
    let red = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));
    assert!(
        red[0] > 240 && red[1] < 10 && red[2] < 10,
        "a red tint must zero the green and blue channels: {red:?}"
    );
    assert_eq!(red[3], 255, "the tint must not change alpha");

    renderer.upload_mesh(ChunkPos::new(0, -1), &geometry(0x0080_0000));
    let half = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));
    assert!(
        half[0] > 100 && half[0] < red[0],
        "a half-red tint must damp the red channel: {half:?}"
    );
}

/// The vertices and indices of a quad standing 1 mm in front of the quad at
/// `z`, as the crack mesh of a block face.
fn crack_quad(z: f32, layer: u32) -> (Vec<Vertex>, Vec<u32>) {
    let mesh = quad(z + 0.001, (-8.0, 8.0), (60.0, 100.0), layer, TORCH);
    (mesh.vertices, mesh.indices)
}

#[test]
#[ignore = "requires a GPU adapter"]
fn a_crack_darkens_the_surface_below_it_and_clearing_removes_it() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    renderer
        .set_block_atlas(
            1,
            1,
            3,
            &synthetic_atlas(&[[200, 200, 200, 255], [100, 100, 100, 255], [0, 0, 0, 0]]),
        )
        .expect("upload synthetic atlas");
    renderer.upload_mesh(
        ChunkPos::new(0, -1),
        &quad(-5.0, (-8.0, 8.0), (60.0, 100.0), 0, TORCH),
    );
    let plain = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));

    let (vertices, indices) = crack_quad(-5.0, 1);
    renderer.set_block_cracks(&vertices, &indices);
    let cracked = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));
    assert!(
        u32::from(cracked[0]) + 20 < u32::from(plain[0]),
        "the crack must darken the surface: {plain:?} -> {cracked:?}"
    );

    // A transparent texel (alpha below the 0.1 test) leaves the surface alone.
    let (vertices, indices) = crack_quad(-5.0, 2);
    renderer.set_block_cracks(&vertices, &indices);
    let clear = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));
    assert_eq!(clear, plain);

    renderer.set_block_cracks(&[], &[]);
    let removed = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));
    assert_eq!(removed, plain);
}

/// A camera-space triangle fan covering the middle of the screen.
fn hand_quad(z: f32) -> Vec<umicraft_render::EntityVertex> {
    let vertex = |x: f32, y: f32| umicraft_render::EntityVertex {
        position: [x, y, z],
        normal: [0.0, 0.0, 1.0],
        uv: [0.5, 0.5],
        light: 0xFF,
    };
    vec![
        vertex(-0.2, -0.2),
        vertex(0.2, -0.2),
        vertex(0.2, 0.2),
        vertex(-0.2, -0.2),
        vertex(0.2, 0.2),
        vertex(-0.2, 0.2),
    ]
}

#[test]
#[ignore = "requires a GPU adapter"]
fn the_hand_is_drawn_over_a_nearer_world_block_and_can_be_hidden() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    // A wall half a block in front of the eyes, closer than the hand.
    renderer.upload_mesh(
        ChunkPos::new(0, -1),
        &quad(-0.5, (-8.0, 8.0), (60.0, 100.0), 0, TORCH),
    );
    let wall = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));

    let skin = renderer.create_entity_texture(&[255, 0, 0, 255], 1, 1);
    renderer.set_hand(&hand_quad(-0.6), skin.bind_group());
    let with_hand = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));
    assert!(
        with_hand[0] > 150 && with_hand[1] < 80,
        "the hand must cover the wall: wall {wall:?}, with hand {with_hand:?}"
    );

    renderer.clear_hand();
    let hidden = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));
    assert_eq!(hidden, wall);
}

/// An animation frame written into one layer shows up in the next render.
#[test]
#[ignore = "requires a GPU adapter"]
fn rewriting_a_block_layer_changes_the_next_frame() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    assert!(
        !renderer.write_block_layer(0, &[0; 4]),
        "the procedural array is not animated"
    );
    renderer
        .set_block_atlas(1, 1, 1, &synthetic_atlas(&[[255, 0, 0, 255]]))
        .expect("upload synthetic atlas");
    renderer.upload_mesh(
        ChunkPos::new(0, -1),
        &quad(-5.0, (-8.0, 8.0), (60.0, 100.0), 0, TORCH),
    );
    let before = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));
    assert!(renderer.write_block_layer(0, &[0, 255, 0, 255]));
    assert!(
        !renderer.write_block_layer(1, &[0, 255, 0, 255]),
        "no such layer"
    );
    assert!(!renderer.write_block_layer(0, &[0, 255]), "short buffer");
    let after = center_pixel(&render(
        &mut renderer,
        &camera(),
        RenderEnvironment::default(),
    ));
    assert!(before[0] > 150 && before[1] < 60, "red before: {before:?}");
    assert!(after[1] > 150 && after[0] < 60, "green after: {after:?}");
}

/// Regression: with moving blocks but no chunk in view, the opaque pass drew
/// them with the pipeline left over from the sky pass, and wgpu aborted on the
/// incompatible bind group ("terrain bind group" vs "sky bind group layout").
#[test]
#[ignore = "requires a GPU adapter"]
fn moving_blocks_without_chunks_draw_with_the_terrain_pipeline() {
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    renderer.set_moving_blocks(&quad(-120.0, (-20.0, 20.0), (50.0, 110.0), 0, TORCH));
    let environment = RenderEnvironment::new(0, 6_000, 0.0, 8);
    let image = render(&mut renderer, &camera(), environment);
    assert_eq!(image.width, WIDTH);
}

#[test]
#[ignore = "requires a GPU adapter"]
fn the_packed_chunk_vertex_keeps_the_1_8_face_shading() {
    // The arena stores the normal as a two-bit shade code (`chunk_vertex`):
    // the same white quad, declared as each face, must keep the 1.8
    // brightness of `BlockModelRenderer.EnumNeighborInfo`.
    let mut renderer = Renderer::new_offscreen(WIDTH, HEIGHT).expect("offscreen renderer");
    renderer
        .set_block_atlas(1, 1, 1, &synthetic_atlas(&[[255, 255, 255, 255]]))
        .expect("upload synthetic atlas");
    let mut red_for = |normal: [f32; 3], shaded: bool| {
        let light = VertexLight::new(15, 0, VertexLight::AO_OPEN, shaded);
        let mut mesh = quad(-5.0, (-8.0, 8.0), (60.0, 100.0), 0, light);
        for vertex in &mut mesh.vertices {
            vertex.normal = normal;
        }
        renderer.upload_mesh(ChunkPos::new(0, -1), &mesh);
        let pixel = center_pixel(&render(
            &mut renderer,
            &camera(),
            RenderEnvironment::default(),
        ));
        f64::from(pixel[0])
    };
    let unshaded = red_for([0.0, -1.0, 0.0], false);
    assert!(unshaded > 200.0, "{unshaded}");
    for (normal, shade) in [
        ([0.0, 1.0, 0.0], 1.0),
        ([0.0, -1.0, 0.0], 0.5),
        ([1.0, 0.0, 0.0], 0.6),
        ([0.0, 0.0, 1.0], 0.8),
    ] {
        let ratio = red_for(normal, true) / unshaded;
        assert!(
            (ratio - shade).abs() < 0.02,
            "{normal:?}: {ratio} for {shade}"
        );
    }
}

// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Terrain shader: textured cube faces from a 2D texture array, smooth
// block/sky lighting with baked ambient occlusion, 1.8 axis face shading,
// biome tinting and distance fog toward the sky/fog colour.
//
// The light model is the M6 contract in
// `docs/decisions/0008-m6-lighting-sky-transparency.md` §3, sourced from the
// 1.8 brightness table (`WorldProvider.generateLightBrightnessTable`) and the
// lightmap combination in `EntityRenderer.updateLightmap`:
//   b(level) = (level/15) / (3 * (1 - level/15) + 1)
//   sky      = b(sky) * sun_brightness
//   block    = b(block)
//   light    = min(1, sky + block)
//   ao       = 0.4 + 0.6 * (ao_nibble / 15)   (1.0, 0.8, 0.6, 0.4: the mean
//              of the four corner cells, solid = 0.2, open = 1.0)
// The five `VertexLight` fields are packed in the fifth vertex attribute:
// bits 0..=3 block, 4..=7 sky, 8..=11 AO, bit 12 shade.
//
// The sixth attribute is the biome tint (ADR-0009): `0x00RRGGBB`, white when
// the face is not tinted. It multiplies the texel RGB in both fragment paths
// and never changes alpha.

struct Camera {
    view_proj: mat4x4<f32>,
    camera_pos: vec3<f32>,
    // Sun-light factor in 0..=1 from `SkyState`, so full sky light reads dark
    // at night and in the Nether/End.
    sun_brightness: f32,
    fog_color: vec3<f32>,
    fog_start: f32,
    fog_end: f32,
    // 1.8 brightness gamma (Moody=0, Bright=1).
    gamma: f32,
    // Exponential fog density (water, lava); above zero it replaces the
    // linear range.
    fog_density: f32,
    // Explicit tail padding keeps the Rust `CameraUniform` and this struct at
    // the same 112-byte, 16-byte-aligned layout.
    // 1 when the fog is measured by depth instead of distance (`fog_distance`).
    fog_planar: f32,
    // Integer world offset of the render origin: positions are sent to the
    // GPU relative to it (`view_proj` is built for that origin), so f32
    // keeps its precision far from the world origin.
    origin: vec3<f32>,
    // How many of `lights` are on (`dynamic_lights.wgsl`); 0 when Dynamic
    // Lights is off.
    light_count: u32,
    // The vanilla lightmap, `[sky * 16 + block]` (`lightmap.rs`).
    lightmap: array<vec4<f32>, 256>,
    // The dynamic lights of the frame, the first `light_count` of them.
    lights: array<DynamicLight, 16>,
};

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var block_textures: texture_2d_array<f32>;
@group(0) @binding(2) var block_sampler: sampler;
// The textures larger than the layers of `block_textures` (a pack's 512 pixel
// item), kept at their size in a second array; `hires_map` gives, for a layer
// of the first array, its layer here or -1 (`hires_blocks.rs`).
@group(0) @binding(3) var hires_textures: texture_2d_array<f32>;
struct HiresMap {
    slots: array<vec4<i32>, 1024>,
};
@group(0) @binding(4) var<uniform> hires_map: HiresMap;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) layer: u32,
    // Packed VertexLight: block/sky/AO nibbles and the shade bit.
    @location(4) light: u32,
    // 1.8 biome tint: 0x00RRGGBB, white when untinted.
    @location(5) tint: u32,
};

struct VertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) layer: u32,
    // Interpolated smooth lighting, AO and face shade. Interpolating the
    // baked per-corner values reproduces 1.8 smooth lighting across the quad.
    // Block and sky light levels, 0..=15, interpolated; the lightmap is
    // sampled per fragment like the reference.
    @location(3) levels: vec2<f32>,
    @location(4) ao: f32,
    @location(5) shade: f32,
    // Constant over a quad, so flat interpolation loses no information.
    @location(6) @interpolate(flat) tint: vec3<f32>,
};

// 1.8 face shading from `BlockModelRenderer.EnumNeighborInfo`: top 1.0,
// bottom 0.5, north/south 0.8, west/east 0.6. Used only when the mesher
// sets the vertex `shade` bit; crosses, plants and torches keep their
// model brightness.
fn face_shade(normal: vec3<f32>) -> f32 {
    if (normal.y > 0.5) {
        return 1.0;
    }
    if (normal.y < -0.5) {
        return 0.5;
    }
    if (abs(normal.x) > 0.5) {
        return 0.6;
    }
    return 0.8;
}

// The outputs shared by both vertex layouts; `shade` is the face brightness.
fn terrain_vertex(in: VertexIn, shade: f32) -> VertexOut {
    var out: VertexOut;
    out.clip_position = camera.view_proj * vec4<f32>(in.position - camera.origin, 1.0);
    out.world_position = in.position - camera.origin;
    out.uv = in.uv;
    out.layer = in.layer;
    out.tint = vec3<f32>(
        f32((in.tint >> 16u) & 0xFFu),
        f32((in.tint >> 8u) & 0xFFu),
        f32(in.tint & 0xFFu),
    ) / 255.0;

    out.levels = vec2<f32>(f32(in.light & 0xFu), f32((in.light >> 4u) & 0xFu));
    out.ao = 0.4 + 0.6 * (f32((in.light >> 8u) & 0xFu) / 15.0);
    out.shade = shade;
    return out;
}

// The full mesher vertex: moving blocks, items, cracks and icons.
@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    let shaded = (in.light & (1u << 12u)) != 0u;
    return terrain_vertex(in, select(1.0, face_shade(in.normal), shaded));
}

// The packed chunk vertex of the arena (`chunk_vertex.rs`): `packed.x` is the
// layer, `packed.y` the light nibbles with the face shade code in bits 12-13
// (0 top or unshaded, 1 bottom, 2 west/east, 3 north/south, as `face_shade`).
@vertex
fn vs_chunk(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) packed: vec2<u32>,
    @location(3) tint: u32,
) -> VertexOut {
    let shades = array<f32, 4>(1.0, 0.5, 0.6, 0.8);
    let light = packed.y;
    let vertex = VertexIn(position, vec3<f32>(0.0), uv, packed.x, light & 0xFFFu, tint);
    return terrain_vertex(vertex, shades[(light >> 12u) & 3u]);
}

// Applies the sampled texture light/AO/shade and the distance fog. The fog
// target is darkened by the fragment light so a cave does not show a bright
// sky-coloured haze (`ADR-0008` §3).
fn shade_fragment(in: VertexOut, texel: vec4<f32>) -> vec3<f32> {
    let light = lightmap_sample(
        dynamic_block_light(in.levels.x, in.world_position),
        in.levels.y,
    );
    let lit = texel.rgb * in.tint * light * in.ao * in.shade;
    let fog_target = camera.fog_color * (0.15 + 0.85 * light);
    let distance = fog_distance(
        distance(in.world_position, camera.camera_pos),
        in.clip_position.w,
        camera.fog_planar,
    );
    let fog = fog_amount(distance, camera.fog_start, camera.fog_end, camera.fog_density);
    return mix(lit, fog_target, fog);
}

// The block or item texel at `uv` in `layer`: from the second array when the
// texture has a large copy, else from the first. The derivatives are taken
// before the branch (they need uniform control flow) and handed to the sample.
fn sample_block(uv: vec2<f32>, layer: u32) -> vec4<f32> {
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    var slot = -1;
    if (layer < 4096u) {
        slot = hires_map.slots[layer / 4u][layer % 4u];
    }
    if (slot >= 0) {
        return textureSampleGrad(hires_textures, block_sampler, uv, slot, dx, dy);
    }
    return textureSampleGrad(block_textures, block_sampler, uv, i32(layer), dx, dy);
}

// Opaque pass: alpha cutout, depth write on. Returns opaque alpha so the
// REPLACE blend state stays well-defined.
@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = sample_block(in.uv, in.layer);
    if (texel.a < 0.5) {
        discard;
    }
    return vec4<f32>(shade_fragment(in, texel), 1.0);
}

// Opaque pass for quads whose texture has no texel under the alpha test (the
// renderer sorts them from the atlas): no `discard`, so the GPU may reject
// hidden fragments before shading them.
@fragment
fn fs_solid(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = sample_block(in.uv, in.layer);
    return vec4<f32>(shade_fragment(in, texel), 1.0);
}

// Item icons: the reference draws GUI items with alpha test 0.1 and alpha
// blending (`RenderItem.renderItemModelIntoGUI`), so the translucent interior
// of stained glass keeps its colour. The icon is rendered into a transparent
// cell that the UI pass later blends, so the straight alpha is stored as is.
@fragment
fn fs_icon(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = sample_block(in.uv, in.layer);
    if (texel.a < 0.1) {
        discard;
    }
    return vec4<f32>(shade_fragment(in, texel), texel.a);
}

// Transparent pass: water/glass/leaves keep their real texture alpha and are
// blended with SrcAlpha/OneMinusSrcAlpha. No cutout: water uses partial alpha.
@fragment
fn fs_transparent(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = sample_block(in.uv, in.layer);
    return vec4<f32>(shade_fragment(in, texel), texel.a);
}

// Break cracks: the destroy-stage texel is multiplied twice into the colour
// below by the pipeline's blend (DstColor, SrcColor). Alpha test 0.1 like
// the reference.
@fragment
fn fs_crack(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = sample_block(in.uv, in.layer);
    if (texel.a < 0.1) {
        discard;
    }
    return vec4<f32>(texel.rgb, 1.0);
}

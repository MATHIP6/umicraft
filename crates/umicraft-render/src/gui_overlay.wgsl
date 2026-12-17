// SPDX-License-Identifier: MIT OR Apache-2.0
//
// GUI overlay shader: NDC quads sampling an RGBA GUI texture atlas. The vertex
// colour tints the texel; alpha blending is handled by the pipeline.

struct VertexIn {
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@group(0) @binding(0) var gui_atlas: texture_2d<f32>;
@group(0) @binding(1) var gui_sampler: sampler;

@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.position = vec4<f32>(in.position, 0.0, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

// An inline glyph of a name tag (ADR-0112): a flat quad at the depth of its
// anchor, one depth per instance, as `vs_tag` of the overlay shader.
struct TagIn {
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) depth: f32,
};

@vertex
fn vs_tag(in: TagIn) -> VertexOut {
    var out: VertexOut;
    out.position = vec4<f32>(in.position, in.depth, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = textureSample(gui_atlas, gui_sampler, in.uv);
    return texel * in.color;
}

// The inverted crosshair: the reference runs it with the alpha test on
// (`GuiIngame.renderGameOverlay` calls `enableAlpha`, `Minecraft` sets
// `alphaFunc(GL_GREATER, 0.1)`), because the inverting blend ignores alpha and
// a pack's transparent white texels would invert the scene like opaque ones.
@fragment
fn fs_alpha_test(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = textureSample(gui_atlas, gui_sampler, in.uv) * in.color;
    if (texel.a <= 0.1) {
        discard;
    }
    return texel;
}

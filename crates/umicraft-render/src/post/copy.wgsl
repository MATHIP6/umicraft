// SPDX-License-Identifier: MIT OR Apache-2.0

// Copies a picture upside down: the targets of a post effect have their
// bottom row first, as in OpenGL, and the rest of the renderer its top row.

@group(0) @binding(0) var source: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

fn flipped(position: vec4<f32>) -> vec4<f32> {
    let at = vec2<i32>(position.xy);
    let last = i32(textureDimensions(source).y) - 1;
    return textureLoad(source, vec2<i32>(at.x, last - at.y), 0);
}

@fragment
fn fs_opaque(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(flipped(position).rgb, 1.0);
}

@fragment
fn fs_copy(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return flipped(position);
}

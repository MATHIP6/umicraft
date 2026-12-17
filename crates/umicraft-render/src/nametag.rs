// SPDX-License-Identifier: MIT OR Apache-2.0

//! Name tags drawn in the world pass with the scene's depth buffer.
//!
//! Vanilla draws a standing player's tag twice (MCP `Render.renderLivingLabel`):
//! the box and a faint copy of the text with the depth test off, so they show
//! through terrain, then the text again at full strength with the depth test
//! on. A crouching player's tag (`RendererLivingEntity.renderName`) is only the
//! box and the faint text, with the depth test on. The UI overlay has no depth
//! test, so the tags come here instead: each one is a flat quad at the depth
//! of its anchor, which is what a billboard is.

use std::ops::Range;

use umicraft_ui::{DrawList, FontAtlas};

use crate::batch_buffer::GrowBuffer;
use crate::overlay::OverlayVertex;
use crate::renderer::{DEPTH_FORMAT, OVERLAY_ATTRIBUTES};
use crate::ui_pass::{UiBatchKind, UiPass};

/// One tag: what is drawn regardless of the scene, what is drawn only where
/// nothing hides it, and the depth (`0..1`) of the anchor. The lists are in
/// window pixels and hold rectangles and text only.
#[derive(Debug, Clone, Default)]
pub struct Nametag {
    /// Drawn without a depth test.
    pub always: DrawList,
    /// Drawn where the tag is not behind the scene.
    pub tested: DrawList,
    /// Normalised device depth of the anchor, as the world pass writes it.
    pub depth: f32,
}

/// What one draw of the tags binds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagDrawKind {
    /// Font glyphs and boxes, without a depth test.
    Always,
    /// Font glyphs and boxes, where the tag is not behind the scene.
    Tested,
    /// Inline glyphs of image `image` of set `set` (ADR-0112), where the tag
    /// is not behind the scene.
    Inline { set: u8, image: u8 },
    /// The client texture `key` (a frame, ADR-0113), with the depth test
    /// where `tested`.
    Texture { key: u64, tested: bool },
}

/// One draw: a vertex range of the shared buffer and the tag it belongs to.
struct TagDraw {
    kind: TagDrawKind,
    vertices: Range<u32>,
    tag: u32,
}

/// The depth-tested pipelines and the buffers of the tags of the frame.
pub(crate) struct NametagRenderer {
    pipeline: wgpu::RenderPipeline,
    /// The depth-tested pipeline over an inline glyph image or a texture.
    inline_pipeline: wgpu::RenderPipeline,
    /// The same without the depth test, for textures drawn with the box.
    image_always_pipeline: wgpu::RenderPipeline,
    scratch: UiPass,
    vertices: GrowBuffer,
    /// One depth per tag, read per instance.
    depths: GrowBuffer,
    draws: Vec<TagDraw>,
    /// What the buffers hold this frame: the vertices of every tag and the
    /// depth of each, rebuilt in place so a steady frame allocates nothing.
    vertex_list: Vec<OverlayVertex>,
    depth_list: Vec<f32>,
    /// Whether the frame has tags to draw.
    active: bool,
}

/// A pipeline that draws flat quads at the depth of their tag, tested against
/// the scene with `compare`, from `shader`'s `vs_tag` and `fs_main`.
fn tag_pipeline(
    device: &wgpu::Device,
    (shader, layout, label): (&wgpu::ShaderModule, &wgpu::BindGroupLayout, &str),
    format: wgpu::TextureFormat,
    compare: wgpu::CompareFunction,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let depth_attribute = [wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32,
        offset: 0,
        shader_location: 3,
    }];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_tag"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<OverlayVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &OVERLAY_ATTRIBUTES,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: 4,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &depth_attribute,
                }),
            ],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(compare),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl NametagRenderer {
    /// `font` is the overlay shader and the font layout, `gui` the GUI overlay
    /// shader and layout the inline glyphs are drawn with.
    pub(crate) fn new(
        device: &wgpu::Device,
        font: (&wgpu::ShaderModule, &wgpu::BindGroupLayout),
        gui: (&wgpu::ShaderModule, &wgpu::BindGroupLayout),
        format: wgpu::TextureFormat,
    ) -> Self {
        Self {
            pipeline: tag_pipeline(
                device,
                (font.0, font.1, "nametag pipeline"),
                format,
                wgpu::CompareFunction::LessEqual,
            ),
            inline_pipeline: tag_pipeline(
                device,
                (gui.0, gui.1, "nametag inline glyph pipeline"),
                format,
                wgpu::CompareFunction::LessEqual,
            ),
            image_always_pipeline: tag_pipeline(
                device,
                (gui.0, gui.1, "nametag image pipeline"),
                format,
                wgpu::CompareFunction::Always,
            ),
            scratch: UiPass::new(1, 1),
            vertices: GrowBuffer::default(),
            depths: GrowBuffer::default(),
            draws: Vec::new(),
            vertex_list: Vec::new(),
            depth_list: Vec::new(),
            active: false,
        }
    }

    /// Replaces the tags of the frame; `size` is the window in pixels.
    ///
    /// The buffers persist and only grow, and the lists that fill them are
    /// reused (F2-5b); a frame with no tag writes nothing.
    pub(crate) fn set(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tags: &[Nametag],
        size: (u32, u32),
        atlas: &FontAtlas,
    ) {
        self.draws.clear();
        self.vertex_list.clear();
        self.depth_list.clear();
        self.active = false;
        if tags.is_empty() {
            return;
        }
        self.scratch.resize(size.0, size.1);
        for (index, tag) in tags.iter().enumerate() {
            let index = index as u32;
            self.append(&tag.always, atlas, TagDrawKind::Always, index);
            self.append(&tag.tested, atlas, TagDrawKind::Tested, index);
            self.depth_list.push(tag.depth);
        }
        // Tags clipped away entirely leave nothing to bind (an empty buffer
        // slice is invalid).
        if self.vertex_list.is_empty() {
            self.draws.clear();
            return;
        }
        self.vertices.write(
            device,
            queue,
            "nametag vertices",
            bytemuck::cast_slice(&self.vertex_list),
        );
        self.depths.write(
            device,
            queue,
            "nametag depths",
            bytemuck::cast_slice(&self.depth_list),
        );
        self.active = true;
    }

    /// Lays `list` out and records its draws: the font batches as `font`, the
    /// inline glyph batches as their image's, except in the copy drawn through
    /// the scene, which has text only.
    fn append(&mut self, list: &DrawList, atlas: &FontAtlas, font: TagDrawKind, tag: u32) {
        self.scratch.rebuild(list, atlas);
        let base = self.vertex_list.len() as u32;
        self.vertex_list.extend_from_slice(self.scratch.vertices());
        for batch in self.scratch.batches() {
            let kind = match batch.kind {
                UiBatchKind::Inline { set, image } if font == TagDrawKind::Tested => {
                    TagDrawKind::Inline { set, image }
                }
                UiBatchKind::Inline { .. } => continue,
                UiBatchKind::Texture { key } => TagDrawKind::Texture {
                    key,
                    tested: font == TagDrawKind::Tested,
                },
                _ => font,
            };
            let first = base + batch.first;
            self.draws.push(TagDraw {
                kind,
                vertices: first..first + batch.count,
                tag,
            });
        }
    }

    /// Draws the tags: `always` with the overlay pipeline, `tested` with the
    /// depth-tested one, both over the UI font atlas, their inline glyphs
    /// over the images of `inline` (by set, then image) and their textures
    /// over `textures` (by key).
    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        overlay_pipeline: &wgpu::RenderPipeline,
        font_bind_group: &wgpu::BindGroup,
        (inline, textures): (
            &[Vec<Option<wgpu::BindGroup>>],
            &std::collections::HashMap<u64, wgpu::BindGroup>,
        ),
    ) {
        let (true, Some(vertices), Some(depths)) =
            (self.active, self.vertices.get(), self.depths.get())
        else {
            return;
        };
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_vertex_buffer(1, depths.slice(..));
        for draw in self.draws.iter().filter(|draw| !draw.vertices.is_empty()) {
            let instances = match draw.kind {
                TagDrawKind::Always => {
                    pass.set_pipeline(overlay_pipeline);
                    pass.set_bind_group(0, font_bind_group, &[]);
                    0..1
                }
                TagDrawKind::Tested => {
                    pass.set_pipeline(&self.pipeline);
                    pass.set_bind_group(0, font_bind_group, &[]);
                    draw.tag..draw.tag + 1
                }
                TagDrawKind::Inline { set, image } => {
                    let Some(group) = inline
                        .get(usize::from(set))
                        .and_then(|images| images.get(usize::from(image)))
                        .and_then(Option::as_ref)
                    else {
                        continue;
                    };
                    pass.set_pipeline(&self.inline_pipeline);
                    pass.set_bind_group(0, group, &[]);
                    draw.tag..draw.tag + 1
                }
                TagDrawKind::Texture { key, tested } => {
                    let Some(group) = textures.get(&key) else {
                        continue;
                    };
                    pass.set_pipeline(if tested {
                        &self.inline_pipeline
                    } else {
                        &self.image_always_pipeline
                    });
                    pass.set_bind_group(0, group, &[]);
                    draw.tag..draw.tag + 1
                }
            };
            pass.draw(draw.vertices.clone(), instances);
        }
    }
}

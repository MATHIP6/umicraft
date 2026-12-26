// SPDX-License-Identifier: MIT OR Apache-2.0

//! A post effect on the graphics device: its programs, its targets, and the
//! passes of a frame.
//!
//! The game is drawn into [`PostChain::scene_view`], [`PostChain::run`] plays
//! the passes, and [`PostChain::present`] puts the result on the screen.

use std::collections::HashMap;

use super::effect::{AuxSource, Pass, PostEffect, MAIN_TARGET};
use super::glsl::{self, Program};
use super::PostError;
use crate::renderer::DEPTH_FORMAT;

/// The format of the targets of an effect.
const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The device and the queue the effect is made with.
#[derive(Clone, Copy)]
pub(crate) struct Gpu<'a> {
    pub(crate) device: &'a wgpu::Device,
    pub(crate) queue: &'a wgpu::Queue,
}

/// What an effect works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PostInput {
    /// The picture of the game, which the result replaces.
    Game,
    /// Silhouettes on nothing, which the effect reads from its `final` target
    /// and leaves there; the result is laid over the game
    /// (`RenderGlobal.renderEntityOutlineFramebuffer`).
    Outlines,
}

impl PostInput {
    /// The target the scene goes to and the result comes from.
    fn target(self) -> &'static str {
        match self {
            Self::Game => MAIN_TARGET,
            Self::Outlines => "final",
        }
    }

    /// The entry point of the copies: the game is opaque.
    fn copy_entry(self) -> &'static str {
        match self {
            Self::Game => "fs_opaque",
            Self::Outlines => "fs_copy",
        }
    }

    /// How the result goes onto the screen
    /// (`tryBlendFuncSeparate(770, 771, 0, 1)`).
    fn blend(self) -> Option<wgpu::BlendState> {
        (self == Self::Outlines).then_some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        })
    }
}

/// A program and the parts of its pass that outlive a change of the size.
struct Stage {
    pass: Pass,
    program: Program,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// The pictures that are not targets, by the name of their sampler.
    images: HashMap<String, (wgpu::TextureView, bool)>,
}

/// A pass ready to be drawn at the current size.
struct Step {
    uniforms: wgpu::Buffer,
    /// The size of the target it reads and of the one it writes.
    sizes: [(u32, u32); 2],
    group: wgpu::BindGroup,
    output: wgpu::TextureView,
}

/// A target and its size.
type Target = (wgpu::TextureView, (u32, u32));

/// What depends on the size of the screen.
struct Targets {
    size: (u32, u32),
    scene: wgpu::TextureView,
    scene_group: wgpu::BindGroup,
    /// The target of [`PostInput::target`].
    entry: wgpu::TextureView,
    entry_group: wgpu::BindGroup,
    steps: Vec<Step>,
}

/// A post effect ready to run.
pub(crate) struct PostChain {
    effect: PostEffect,
    input: PostInput,
    stages: Vec<Stage>,
    copy_layout: wgpu::BindGroupLayout,
    /// Scene to the entry target, and the entry target to the screen.
    enter: wgpu::RenderPipeline,
    leave: wgpu::RenderPipeline,
    samplers: Samplers,
    scene_format: wgpu::TextureFormat,
    targets: Targets,
}

/// The samplers of the targets and of the pictures.
struct Samplers {
    /// `Framebuffer.setFramebufferFilter(GL_NEAREST)`, clamped.
    target: wgpu::Sampler,
    /// A picture repeats, with or without filtering.
    image: [wgpu::Sampler; 2],
}

impl PostChain {
    /// Translates and builds `effect` for a screen of `size` pixels drawn in
    /// `format`.
    ///
    /// # Errors
    ///
    /// [`PostError`] when a program does not translate, the device refuses it or
    /// the effect does not have the target of `input`.
    pub(crate) fn new(
        gpu: Gpu<'_>,
        effect: &PostEffect,
        input: PostInput,
        size: (u32, u32),
        format: wgpu::TextureFormat,
    ) -> Result<Self, PostError> {
        let device = gpu.device;
        let largest = device.limits().max_texture_dimension_2d;
        for (name, size) in &effect.targets {
            let fits = |edge: u32| (1..=largest).contains(&edge);
            if size.is_some_and(|(width, height)| !fits(width) || !fits(height)) {
                return Err(PostError::TargetSize(name.clone()));
            }
        }
        let entry = input.target();
        if entry != MAIN_TARGET && !effect.targets.iter().any(|(name, _)| name == entry) {
            return Err(PostError::UnknownTarget(entry.to_owned()));
        }
        // A pack writes the programs: whatever naga let through and the device
        // refuses must be an error, not the panic of an uncaptured one.
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let built = Self::build(gpu, effect, input, size, format);
        match pollster::block_on(scope.pop()) {
            Some(error) => Err(PostError::Device(error.to_string())),
            None => built,
        }
    }

    fn build(
        gpu: Gpu<'_>,
        effect: &PostEffect,
        input: PostInput,
        size: (u32, u32),
        format: wgpu::TextureFormat,
    ) -> Result<Self, PostError> {
        let device = gpu.device;
        let stages = effect
            .passes
            .iter()
            .map(|pass| Stage::new(gpu, pass))
            .collect::<Result<Vec<_>, _>>()?;
        let copy_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post copy layout"),
            entries: &[texture_entry(0)],
        });
        let samplers = Samplers {
            target: sampler(device, wgpu::AddressMode::ClampToEdge, false),
            image: [false, true].map(|b| sampler(device, wgpu::AddressMode::Repeat, b)),
        };
        let targets = Targets::new(
            gpu,
            (effect, input),
            &stages,
            &samplers,
            &copy_layout,
            size,
            format,
        );
        Ok(Self {
            effect: effect.clone(),
            input,
            stages,
            enter: copy_pipeline(
                device,
                &copy_layout,
                input.copy_entry(),
                TARGET_FORMAT.into(),
                false,
            ),
            leave: copy_pipeline(
                device,
                &copy_layout,
                input.copy_entry(),
                wgpu::ColorTargetState {
                    format,
                    blend: input.blend(),
                    write_mask: wgpu::ColorWrites::ALL,
                },
                true,
            ),
            copy_layout,
            samplers,
            scene_format: format,
            targets,
        })
    }

    /// Makes the targets again for a screen of `size` pixels.
    pub(crate) fn resize(&mut self, gpu: Gpu<'_>, size: (u32, u32)) {
        self.targets = Targets::new(
            gpu,
            (&self.effect, self.input),
            &self.stages,
            &self.samplers,
            &self.copy_layout,
            size,
            self.scene_format,
        );
    }

    /// The picture the game is drawn into, its top row first.
    pub(crate) fn scene_view(&self) -> &wgpu::TextureView {
        &self.targets.scene
    }

    /// Writes the uniforms of the frame. `time` runs from 0 to 1 every second
    /// (`ShaderGroup.loadShaderGroup`).
    pub(crate) fn prepare(&self, queue: &wgpu::Queue, time: f32) {
        for (stage, step) in self.stages.iter().zip(&self.targets.steps) {
            let bytes = stage.uniforms(step.sizes, self.targets.size, time);
            queue.write_buffer(&step.uniforms, 0, &bytes);
        }
    }

    /// Plays the passes over the scene.
    pub(crate) fn run(&self, encoder: &mut wgpu::CommandEncoder) {
        let targets = &self.targets;
        draw(
            encoder,
            &targets.entry,
            &self.enter,
            &targets.scene_group,
            0..3,
        );
        for (stage, step) in self.stages.iter().zip(&targets.steps) {
            draw(encoder, &step.output, &stage.pipeline, &step.group, 0..4);
        }
    }

    /// Draws the result over the target of `pass`, which has the depth buffer.
    pub(crate) fn present(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.leave);
        pass.set_bind_group(0, &self.targets.entry_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl Stage {
    fn new(gpu: Gpu<'_>, pass: &Pass) -> Result<Self, PostError> {
        let device = gpu.device;
        let program =
            glsl::translate(&pass.vertex, &pass.fragment).map_err(|source| PostError::Program {
                program: pass.program.clone(),
                source,
            })?;
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        for index in 0..program.samplers.len() as u32 {
            entries.push(texture_entry(1 + 2 * index));
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 2 + 2 * index,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            });
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post program layout"),
            entries: &entries,
        });
        let module = |module: &naga::Module| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(&pass.program),
                source: wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(module.clone())),
            })
        };
        let pipeline = pipeline(
            device,
            &layout,
            (&module(&program.vertex), "main"),
            (&module(&program.fragment), "main"),
            wgpu::PrimitiveTopology::TriangleStrip,
            wgpu::ColorTargetState {
                format: TARGET_FORMAT,
                blend: pass.blend,
                write_mask: wgpu::ColorWrites::ALL,
            },
            None,
        );
        let images = pass
            .aux
            .iter()
            .filter_map(|aux| match &aux.source {
                AuxSource::Image {
                    rgba,
                    size,
                    bilinear,
                } => Some((aux.sampler.clone(), (upload(gpu, rgba, *size), *bilinear))),
                AuxSource::Target(_) => None,
            })
            .collect();
        Ok(Self {
            pass: pass.clone(),
            program,
            pipeline,
            layout,
            images,
        })
    }

    /// The uniform block: the values of the files, then the ones
    /// `Shader.loadShader` sets for every program.
    fn uniforms(&self, [input, output]: [(u32, u32); 2], screen: (u32, u32), time: f32) -> Vec<u8> {
        let pixels = |(width, height): (u32, u32)| [width as f32, height as f32];
        let (input, output, screen) = (pixels(input), pixels(output), pixels(screen));
        // Pixels from the top left corner of the screen to clip space.
        let projection = [
            2.0 / screen[0],
            0.0,
            0.0,
            0.0,
            0.0,
            -2.0 / screen[1],
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
            -1.0,
            1.0,
            0.0,
            1.0,
        ];
        let mut values: Vec<(&str, &[f32])> = self
            .pass
            .uniforms
            .iter()
            .map(|(name, values)| (name.as_str(), values.as_slice()))
            .collect();
        let time = [time];
        values.extend([
            ("ProjMat", &projection[..]),
            ("InSize", &input[..]),
            ("OutSize", &output[..]),
            ("ScreenSize", &screen[..]),
            ("Time", &time[..]),
        ]);
        self.program.uniforms.pack(&values)
    }

    /// The bind group of the pass, its samplers found by name; one that is not
    /// bound reads the input, which OpenGL has on unit 0.
    fn group(
        &self,
        device: &wgpu::Device,
        uniforms: &wgpu::Buffer,
        samplers: &Samplers,
        target: &impl Fn(&str) -> Target,
    ) -> wgpu::BindGroup {
        let bound: Vec<_> = self
            .program
            .samplers
            .iter()
            .map(|name| {
                if let Some((view, bilinear)) = self.images.get(name) {
                    return (view.clone(), &samplers.image[usize::from(*bilinear)]);
                }
                let aux = self.pass.aux.iter().find(|aux| aux.sampler == *name);
                let source = match aux.map(|aux| &aux.source) {
                    Some(AuxSource::Target(id)) => id,
                    _ => &self.pass.input,
                };
                (target(source).0, &samplers.target)
            })
            .collect();
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniforms.as_entire_binding(),
        }];
        for (index, (view, sampler)) in (0..).zip(&bound) {
            entries.push(wgpu::BindGroupEntry {
                binding: 1 + 2 * index,
                resource: wgpu::BindingResource::TextureView(view),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 2 + 2 * index,
                resource: wgpu::BindingResource::Sampler(sampler),
            });
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post program group"),
            layout: &self.layout,
            entries: &entries,
        })
    }
}

impl Targets {
    fn new(
        gpu: Gpu<'_>,
        (effect, input): (&PostEffect, PostInput),
        stages: &[Stage],
        samplers: &Samplers,
        copy_layout: &wgpu::BindGroupLayout,
        size: (u32, u32),
        format: wgpu::TextureFormat,
    ) -> Self {
        let device = gpu.device;
        let make =
            |size, format| texture(device, size, format, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let view = |texture: wgpu::Texture| texture.create_view(&Default::default());
        let scene = view(make(size, format));
        let main = view(make(size, TARGET_FORMAT));
        let named: HashMap<&str, Target> = effect
            .targets
            .iter()
            .map(|(name, own)| {
                let size = own.unwrap_or(size);
                (name.as_str(), (view(make(size, TARGET_FORMAT)), size))
            })
            .collect();
        // The loader made sure that every name but the main one is there.
        let target = |name: &str| {
            named
                .get(name)
                .filter(|_| name != MAIN_TARGET)
                .cloned()
                .unwrap_or_else(|| (main.clone(), size))
        };
        let entry = target(input.target()).0;
        let steps = stages
            .iter()
            .map(|stage| {
                let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("post uniforms"),
                    size: stage.program.uniforms.size() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let (output, output_size) = target(&stage.pass.output);
                Step {
                    group: stage.group(device, &uniforms, samplers, &target),
                    sizes: [target(&stage.pass.input).1, output_size],
                    uniforms,
                    output,
                }
            })
            .collect();
        let copy_group = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("post copy group"),
                layout: copy_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                }],
            })
        };
        Self {
            size,
            scene_group: copy_group(&scene),
            entry_group: copy_group(&entry),
            scene,
            entry,
            steps,
        }
    }
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler(device: &wgpu::Device, address: wgpu::AddressMode, bilinear: bool) -> wgpu::Sampler {
    let filter = if bilinear {
        wgpu::FilterMode::Linear
    } else {
        wgpu::FilterMode::Nearest
    };
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("post sampler"),
        address_mode_u: address,
        address_mode_v: address,
        mag_filter: filter,
        min_filter: filter,
        ..Default::default()
    })
}

/// A texture that can be sampled, and used as `usage` says.
fn texture(
    device: &wgpu::Device,
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("post texture"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// Uploads a picture of an effect.
fn upload(gpu: Gpu<'_>, rgba: &[u8], (width, height): (u32, u32)) -> wgpu::TextureView {
    let texture = texture(
        gpu.device,
        (width, height),
        TARGET_FORMAT,
        wgpu::TextureUsages::COPY_DST,
    );
    gpu.queue.write_texture(
        texture.as_image_copy(),
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        texture.size(),
    );
    texture.create_view(&Default::default())
}

/// The pipeline that copies a picture upside down: onto a target, or onto the
/// screen inside the main pass, whose depth buffer it leaves alone.
fn copy_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    entry: &str,
    target: wgpu::ColorTargetState,
    in_main_pass: bool,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("post copy shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("copy.wgsl").into()),
    });
    pipeline(
        device,
        layout,
        (&shader, "vs_full"),
        (&shader, entry),
        wgpu::PrimitiveTopology::TriangleList,
        target,
        in_main_pass.then(|| wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
    )
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    (vertex, vertex_entry): (&wgpu::ShaderModule, &str),
    (fragment, fragment_entry): (&wgpu::ShaderModule, &str),
    topology: wgpu::PrimitiveTopology,
    target: wgpu::ColorTargetState,
    depth_stencil: Option<wgpu::DepthStencilState>,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("post pipeline layout"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("post pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: vertex,
            entry_point: Some(vertex_entry),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: fragment,
            entry_point: Some(fragment_entry),
            targets: &[Some(target)],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology,
            ..Default::default()
        },
        depth_stencil,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// One full-screen pass onto a cleared target (`Framebuffer.framebufferClear`).
fn draw(
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    group: &wgpu::BindGroup,
    vertices: std::ops::Range<u32>,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("post pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.draw(vertices, 0..1);
}

//! Draws a [`Scene`] with wgpu, which runs on every platform and in browsers.

use std::collections::HashMap;
use std::sync::Arc;

use crate::gpu_pipelines::{attributes, depth_state, sampler, target, COLOUR, COPY_SHADER, DEPTH};
use crate::scene::{
    Copy, Draw, PixelBlock, Raster, Scene, ShaderKey, TextureData, TextureId, VertexBlock, Work,
    EFB_HEIGHT, EFB_WIDTH, VERTEX_HEAD,
};
use crate::shader;

const VERTEX_BLOCK: u64 = std::mem::size_of::<VertexBlock>() as u64;
const PIXEL_BLOCK: u64 = std::mem::size_of::<PixelBlock>() as u64;
const COPY_BLOCK: u64 = 256;

struct Picture {
    view: wgpu::TextureView,
    texture: wgpu::Texture,
}

struct Buffers {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    vertex_blocks: wgpu::Buffer,
    pixel_blocks: wgpu::Buffer,
    copies: wgpu::Buffer,
    constants: wgpu::BindGroup,
}

/// What a frame cost, for measuring.
#[derive(Default, Clone, Copy, Debug)]
pub struct Cost {
    pub draws: u32,
    pub new_pipelines: u32,
    pub new_shaders: u32,
    pub texture_bytes: u64,
    pub uniform_bytes: u64,
    pub vertex_bytes: u64,
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub name: String,
    scale: u32,
    colour: Picture,
    depth: Picture,
    constants_layout: wgpu::BindGroupLayout,
    textures_layout: wgpu::BindGroupLayout,
    draw_layout: wgpu::PipelineLayout,
    copy_layout: wgpu::BindGroupLayout,
    copy_module: wgpu::ShaderModule,
    copy_colours: wgpu::RenderPipeline,
    copy_depths: wgpu::RenderPipeline,
    clears: HashMap<[bool; 3], wgpu::RenderPipeline>,
    smooth: wgpu::Sampler,
    modules: HashMap<Arc<ShaderKey>, wgpu::ShaderModule>,
    pipelines: HashMap<(Arc<ShaderKey>, Raster), wgpu::RenderPipeline>,
    samplers: HashMap<u32, wgpu::Sampler>,
    textures: HashMap<u32, Picture>,
    copies: HashMap<u32, Picture>,
    groups: HashMap<([TextureId; 8], [u32; 8]), wgpu::BindGroup>,
    empty: Picture,
    buffers: Option<Buffers>,
    shown: Option<Picture>,
    pub shown_size: [u32; 2],
    pub cost: Cost,
}

fn bytes<const N: usize>(rows: &[[[f32; 4]; N]]) -> Vec<u8> {
    rows.iter()
        .flatten()
        .flatten()
        .flat_map(|number| number.to_le_bytes())
        .collect()
}

impl Gpu {
    /// `scale` times as many lines and columns as the console draws.
    pub fn new(scale: u32) -> Result<Self, String> {
        let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        let instance = wgpu::Instance::new(descriptor.with_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let info = adapter.get_info();
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("nostyra-gamecube"),
            required_limits: wgpu::Limits {
                max_buffer_size: adapter.limits().max_buffer_size,
                ..Default::default()
            },
            ..Default::default()
        };
        let (device, queue) =
            pollster::block_on(adapter.request_device(&descriptor)).map_err(|e| e.to_string())?;
        Ok(Self::with_device(
            device,
            queue,
            format!("{} ({:?})", info.name, info.backend),
            scale,
        ))
    }

    fn with_device(device: wgpu::Device, queue: wgpu::Queue, name: String, scale: u32) -> Self {
        let uniform = |binding, stages, size| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: stages,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: std::num::NonZeroU64::new(size),
            },
            count: None,
        };
        let sampled = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let filtering = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries,
            })
        };
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let constants_layout = layout(&[
            uniform(0, both, VERTEX_BLOCK),
            uniform(1, both, PIXEL_BLOCK),
        ]);
        let mut entries: Vec<_> = (0..8).map(|i| sampled(i, float)).collect();
        entries.extend((8..16).map(filtering));
        let textures_layout = layout(&entries);
        let copy_layout = layout(&[
            uniform(0, both, 48),
            sampled(1, float),
            sampled(2, wgpu::TextureSampleType::Depth),
            filtering(3),
        ]);
        let pipeline_layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let draw_layout = pipeline_layout(&[Some(&constants_layout), Some(&textures_layout)]);
        let copy_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("copy"),
            source: wgpu::ShaderSource::Wgsl(COPY_SHADER.into()),
        });
        let copy_pipeline = |entry: &str| {
            full_screen(
                &device,
                &pipeline_layout(&[Some(&copy_layout)]),
                &copy_module,
                entry,
                None,
                wgpu::ColorWrites::ALL,
            )
        };
        let target = |format| {
            picture(
                &device,
                [EFB_WIDTH * scale, EFB_HEIGHT * scale],
                1,
                format,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
        };
        Self {
            colour: target(COLOUR),
            depth: target(DEPTH),
            copy_colours: copy_pipeline("colours"),
            copy_depths: copy_pipeline("depths"),
            clears: HashMap::new(),
            smooth: sampler(&device, 0x90),
            empty: picture(
                &device,
                [1, 1],
                1,
                COLOUR,
                wgpu::TextureUsages::TEXTURE_BINDING,
            ),
            constants_layout,
            textures_layout,
            draw_layout,
            copy_layout,
            copy_module,
            modules: HashMap::new(),
            pipelines: HashMap::new(),
            samplers: HashMap::new(),
            textures: HashMap::new(),
            copies: HashMap::new(),
            groups: HashMap::new(),
            buffers: None,
            shown: None,
            shown_size: [0; 2],
            cost: Cost::default(),
            device,
            queue,
            name,
            scale,
        }
    }

    /// Draws everything in `scene`.
    pub fn draw(&mut self, scene: &Scene) {
        self.cost = Cost::default();
        for texture in &scene.textures {
            self.upload(texture);
        }
        self.prepare_buffers(scene);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut at = 0;
        let mut copies = 0;
        while at < scene.work.len() {
            if let Work::Copy(copy) = &scene.work[at] {
                self.prepare_copy(copy);
                self.copy(&mut encoder, copy, copies);
                copies += 1;
                at += 1;
                continue;
            }
            let end = scene.work[at..]
                .iter()
                .position(|w| matches!(w, Work::Copy(_)))
                .map_or(scene.work.len(), |n| at + n);
            // Only now: a copy may just have made a texture anew.
            for work in &scene.work[at..end] {
                if let Work::Draw(draw) = work {
                    if draw.indices != 0 {
                        self.prepare(draw);
                    }
                }
            }
            self.draw_pass(&mut encoder, &scene.work[at..end]);
            at = end;
        }
        self.queue.submit([encoder.finish()]);
        for id in &scene.dropped {
            self.textures.remove(id);
        }
        if !scene.dropped.is_empty() {
            self.groups.clear();
        }
    }

    fn upload(&mut self, data: &TextureData) {
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let picture = picture(
            &self.device,
            [data.width, data.height],
            data.levels.len() as u32,
            COLOUR,
            usage,
        );
        for (level, pixels) in data.levels.iter().enumerate() {
            let width = (data.width >> level).max(1);
            let height = (data.height >> level).max(1);
            self.cost.texture_bytes += pixels.len() as u64;
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &picture.texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                size([width, height]),
            );
        }
        self.textures.insert(data.id, picture);
    }

    fn prepare_buffers(&mut self, scene: &Scene) {
        let indices: Vec<u8> = scene.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let (vertex_blocks, pixel_blocks) =
            (bytes(&scene.vertex_blocks), bytes(&scene.pixel_blocks));
        let mut copies = Vec::new();
        for work in &scene.work {
            if let Work::Copy(copy) = work {
                copies.extend(copy_block(copy, self.scale));
                copies.extend(clear_block(copy));
            }
        }
        self.cost.uniform_bytes = (vertex_blocks.len() + pixel_blocks.len()) as u64;
        self.cost.vertex_bytes = (scene.vertices.len() + indices.len()) as u64;
        let wanted = [
            scene.vertices.len(),
            indices.len(),
            vertex_blocks.len(),
            pixel_blocks.len(),
            copies.len(),
        ];
        let fits = self.buffers.as_ref().is_some_and(|b| {
            [
                &b.vertices,
                &b.indices,
                &b.vertex_blocks,
                &b.pixel_blocks,
                &b.copies,
            ]
            .iter()
            .zip(wanted)
            .all(|(buffer, bytes)| buffer.size() >= bytes as u64)
        });
        if !fits {
            self.buffers = Some(self.make_buffers(wanted));
        }
        if let Some(b) = &self.buffers {
            for (buffer, data) in [
                (&b.vertices, &scene.vertices),
                (&b.indices, &indices),
                (&b.vertex_blocks, &vertex_blocks),
                (&b.pixel_blocks, &pixel_blocks),
                (&b.copies, &copies),
            ] {
                if !data.is_empty() {
                    self.queue.write_buffer(buffer, 0, data);
                }
            }
        }
    }

    fn make_buffers(&self, wanted: [usize; 5]) -> Buffers {
        let make = |bytes: usize, usage| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (bytes as u64 * 3 / 2).max(0x1_0000).next_multiple_of(256),
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let vertex_blocks = make(wanted[2], wgpu::BufferUsages::UNIFORM);
        let pixel_blocks = make(wanted[3], wgpu::BufferUsages::UNIFORM);
        let part = |binding, buffer, bytes| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: std::num::NonZeroU64::new(bytes),
            }),
        };
        let constants = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.constants_layout,
            entries: &[
                part(0, &vertex_blocks, VERTEX_BLOCK),
                part(1, &pixel_blocks, PIXEL_BLOCK),
            ],
        });
        Buffers {
            vertices: make(wanted[0], wgpu::BufferUsages::VERTEX),
            indices: make(wanted[1], wgpu::BufferUsages::INDEX),
            copies: make(wanted[4], wgpu::BufferUsages::UNIFORM),
            vertex_blocks,
            pixel_blocks,
            constants,
        }
    }

    /// Makes the pipeline and the textures of a draw, unless they are there.
    fn prepare(&mut self, draw: &Draw) {
        self.cost.draws += 1;
        let place = (draw.shader.clone(), draw.raster);
        if !self.pipelines.contains_key(&place) {
            let pipeline = self.make_pipeline(draw);
            self.pipelines.insert(place, pipeline);
            self.cost.new_pipelines += 1;
        }
        for &mode in &draw.samplers {
            let device = &self.device;
            self.samplers
                .entry(mode)
                .or_insert_with(|| sampler(device, mode));
        }
        let place = (draw.textures, draw.samplers);
        if self.groups.contains_key(&place) {
            return;
        }
        let views: Vec<_> = draw
            .textures
            .iter()
            .map(|id| {
                let picture = match id {
                    TextureId::None => None,
                    TextureId::Memory(id) => self.textures.get(id),
                    TextureId::Copy(at) => self.copies.get(at),
                };
                &picture.unwrap_or(&self.empty).view
            })
            .collect();
        let mut entries: Vec<_> = views
            .iter()
            .enumerate()
            .map(|(i, view)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: wgpu::BindingResource::TextureView(view),
            })
            .collect();
        for (i, mode) in draw.samplers.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: 8 + i as u32,
                resource: wgpu::BindingResource::Sampler(&self.samplers[mode]),
            });
        }
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.textures_layout,
            entries: &entries,
        });
        self.groups.insert(place, group);
    }

    fn make_pipeline(&mut self, draw: &Draw) -> wgpu::RenderPipeline {
        let device = &self.device;
        let cost = &mut self.cost;
        let module = self.modules.entry(draw.shader.clone()).or_insert_with(|| {
            cost.new_shaders += 1;
            let source = shader::source(&draw.shader);
            if let Ok(folder) = std::env::var("SHADERS") {
                let name = format!("{folder}/{}.wgsl", cost.new_shaders);
                let _ = std::fs::write(name, &source);
            }
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        });
        let coordinates = draw.shader.coordinates as usize;
        let attributes = attributes(coordinates);
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&self.draw_layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: (VERTEX_HEAD + 8 * coordinates) as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                front_face: wgpu::FrontFace::Cw,
                cull_mode: match draw.raster.cull {
                    1 => Some(wgpu::Face::Back),
                    2 => Some(wgpu::Face::Front),
                    _ => None,
                },
                ..Default::default()
            },
            depth_stencil: Some(depth_state(&draw.raster)),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some("pixel"),
                compilation_options: Default::default(),
                targets: &[Some(target(&draw.raster))],
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    fn draw_pass(&self, encoder: &mut wgpu::CommandEncoder, work: &[Work]) {
        let Some(buffers) = &self.buffers else { return };
        let mut pass = self.pass(encoder);
        pass.set_index_buffer(buffers.indices.slice(..), wgpu::IndexFormat::Uint32);
        let scale = self.scale;
        for work in work {
            let Work::Draw(draw) = work else { continue };
            let [x, y, w, h] = draw.scissor.map(|v| v * scale);
            if draw.indices == 0 || w == 0 || h == 0 || draw.raster.cull == 3 {
                continue;
            }
            let place = (draw.shader.clone(), draw.raster);
            let Some(pipeline) = self.pipelines.get(&place) else {
                continue;
            };
            pass.set_pipeline(pipeline);
            pass.set_scissor_rect(x, y, w, h);
            pass.set_bind_group(
                0,
                &buffers.constants,
                &[
                    draw.vertex_block * VERTEX_BLOCK as u32,
                    draw.pixel_block * PIXEL_BLOCK as u32,
                ],
            );
            pass.set_bind_group(1, &self.groups[&(draw.textures, draw.samplers)], &[]);
            pass.set_vertex_buffer(0, buffers.vertices.slice(u64::from(draw.vertices_at)..));
            pass.draw_indexed(draw.first_index..draw.first_index + draw.indices, 0, 0..1);
        }
    }

    /// Goes on in the frame buffer.
    fn pass<'a>(&self, encoder: &'a mut wgpu::CommandEncoder) -> wgpu::RenderPass<'a> {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.colour.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }

    fn prepare_copy(&mut self, copy: &Copy) {
        let wanted = copy_size(copy, self.scale);
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        let fits = |picture: Option<&Picture>| {
            picture.is_some_and(|p| [p.texture.width(), p.texture.height()] == wanted)
        };
        if copy.show {
            if !fits(self.shown.as_ref()) {
                self.shown = Some(picture(&self.device, wanted, 1, COLOUR, usage));
                self.shown_size = wanted;
            }
        } else if !fits(self.copies.get(&copy.to)) {
            let picture = picture(&self.device, wanted, 1, COLOUR, usage);
            self.copies.insert(copy.to, picture);
            self.groups.clear();
        }
        if copy.clear.is_some() && !self.clears.contains_key(&copy.clear_mask) {
            let [colour, alpha, depth] = copy.clear_mask;
            let mut writes = wgpu::ColorWrites::empty();
            if colour {
                writes |= wgpu::ColorWrites::COLOR;
            }
            if alpha {
                writes |= wgpu::ColorWrites::ALPHA;
            }
            let state = wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(depth),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            };
            let layout = self
                .device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: None,
                    bind_group_layouts: &[Some(&self.copy_layout)],
                    immediate_size: 0,
                });
            let pipeline = full_screen(
                &self.device,
                &layout,
                &self.copy_module,
                "clear",
                Some(state),
                writes,
            );
            self.clears.insert(copy.clear_mask, pipeline);
        }
    }

    fn copy(&self, encoder: &mut wgpu::CommandEncoder, copy: &Copy, number: u32) {
        let Some(buffers) = &self.buffers else { return };
        let to = if copy.show {
            self.shown.as_ref()
        } else {
            self.copies.get(&copy.to)
        };
        let Some(to) = to else { return };
        let group = |colour: &wgpu::TextureView, depth: &wgpu::TextureView| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.copy_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &buffers.copies,
                            offset: 0,
                            size: std::num::NonZeroU64::new(48),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(colour),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.smooth),
                    },
                ],
            })
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &to.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(if copy.from_depth {
                &self.copy_depths
            } else {
                &self.copy_colours
            });
            let source = group(&self.colour.view, &self.depth.view);
            pass.set_bind_group(0, &source, &[number * 2 * COPY_BLOCK as u32]);
            pass.draw(0..3, 0..1);
        }
        if let (Some(_), Some(pipeline)) = (copy.clear, self.clears.get(&copy.clear_mask)) {
            // The frame buffer cannot be read while it is cleared.
            let depth = self.empty_depth();
            let nothing = group(&self.empty.view, &depth);
            let mut pass = self.pass(encoder);
            let [x, y, w, h] = copy.source;
            let (x, y) = (x.min(EFB_WIDTH), y.min(EFB_HEIGHT));
            let (w, h) = (w.min(EFB_WIDTH - x), h.min(EFB_HEIGHT - y));
            if w != 0 && h != 0 {
                let s = self.scale;
                pass.set_pipeline(pipeline);
                pass.set_scissor_rect(x * s, y * s, w * s, h * s);
                pass.set_bind_group(0, &nothing, &[(number * 2 + 1) * COPY_BLOCK as u32]);
                pass.draw(0..3, 0..1);
            }
        }
    }

    fn empty_depth(&self) -> wgpu::TextureView {
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
        picture(&self.device, [1, 1], 1, DEPTH, usage).view
    }

    /// Waits until everything is drawn.
    pub fn wait(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }

    /// The picture on the television, as RGBA.
    pub fn read_shown(&self) -> Option<Vec<u8>> {
        let shown = self.shown.as_ref()?;
        let [width, height] = self.shown_size;
        let row = (width * 4).next_multiple_of(256);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            shown.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            shown.texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        self.wait();
        let data = buffer.get_mapped_range(..).ok()?;
        Some(
            data.chunks_exact(row as usize)
                .flat_map(|line| line[..width as usize * 4].to_vec())
                .collect(),
        )
    }
}

fn size([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn picture(
    device: &wgpu::Device,
    dimensions: [u32; 2],
    levels: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> Picture {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: size(dimensions),
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    Picture {
        view: texture.create_view(&Default::default()),
        texture,
    }
}

fn full_screen(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
    depth_stencil: Option<wgpu::DepthStencilState>,
    write_mask: wgpu::ColorWrites,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("corner"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: COLOUR,
                blend: None,
                write_mask,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn copy_size(copy: &Copy, scale: u32) -> [u32; 2] {
    let by = if copy.half { 2 } else { 1 };
    [
        (copy.source[2] * scale / by).max(1),
        (copy.source[3] * scale / by).max(1),
    ]
}

fn block(rect: [f32; 4], colour: [f32; 4], how: [u32; 4]) -> Vec<u8> {
    let mut data: Vec<u8> = rect
        .iter()
        .chain(&colour)
        .flat_map(|v| v.to_le_bytes())
        .collect();
    data.extend(how.iter().flat_map(|v| v.to_le_bytes()));
    data.resize(COPY_BLOCK as usize, 0);
    data
}

fn copy_block(copy: &Copy, _scale: u32) -> Vec<u8> {
    let [x, y, w, h] = copy.source.map(|v| v as f32);
    let (width, height) = (EFB_WIDTH as f32, EFB_HEIGHT as f32);
    let format = if copy.show { 4 } else { copy.format };
    block(
        [x / width, y / height, w / width, h / height],
        [0.0; 4],
        [
            format,
            u32::from(copy.intensity && !copy.show),
            u32::from(copy.clear_mask[1]),
            0,
        ],
    )
}

fn clear_block(copy: &Copy) -> Vec<u8> {
    let (colour, depth) = copy.clear.unwrap_or_default();
    block(colour, [0.0, 0.0, 0.0, depth], [0; 4])
}

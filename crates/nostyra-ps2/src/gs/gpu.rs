//! Draws scenes with wgpu, which runs on every platform and in browsers. The graphics
//! chip's memory is one buffer, and everything is done to it by compute shaders.

use std::collections::HashMap;

use super::bins::{Bins, Tiles, PREPARED_WORDS};
use super::memory::{Pages, PAGES, WORDS};
use super::scene::{Corner, Look, Move, Scene, Show, Upload, Work, LOOK_WORDS};
use super::shader::{self, Kind};
use super::Chip;
use crate::time::seconds as now;

const PAGE_BYTES: usize = 8192;
const BLOCK: u64 = 256;
/// The widest picture times the highest.
const SHOWN: u64 = 1024 * 1024 * 4;
const MOVED: u64 = 2048 * 2048 * 4;
/// Workgroups that one call may have.
const MOST_GROUPS: u32 = 65535;

/// A buffer that grows.
struct Growing {
    buffer: wgpu::Buffer,
    label: &'static str,
}

impl Growing {
    fn new(device: &wgpu::Device, label: &'static str) -> Self {
        Self {
            buffer: storage(device, label, 1 << 16),
            label,
        }
    }

    /// Puts words into it; true if it is a new buffer.
    fn fill(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) -> bool {
        let grows = self.buffer.size() < bytes.len() as u64;
        if grows {
            let size = (bytes.len() as u64).next_power_of_two();
            self.buffer = storage(device, self.label, size);
        }
        if !bytes.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytes);
        }
        grows
    }
}

fn storage(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::UNIFORM,
        mapped_at_creation: false,
    })
}

struct Pipelines {
    blocks: wgpu::ComputePipeline,
    parts: wgpu::ComputePipeline,
    take: wgpu::ComputePipeline,
    put: wgpu::ComputePipeline,
    show: wgpu::ComputePipeline,
    draw: HashMap<Kind, wgpu::ComputePipeline>,
}

struct Buffers {
    memory: wgpu::Buffer,
    uniforms: Growing,
    corners: Growing,
    shapes: Growing,
    looks: Growing,
    palettes: Growing,
    lists: Growing,
    data: Growing,
    between: wgpu::Buffer,
    /// Pages of `memory` as they were before a shape that reads where it writes.
    copied: wgpu::Buffer,
    shown: wgpu::Buffer,
}

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub name: String,
    draw_layout: wgpu::BindGroupLayout,
    work_layout: wgpu::BindGroupLayout,
    show_layout: wgpu::BindGroupLayout,
    pipelines: Pipelines,
    buffers: Buffers,
    bins: Bins,
    pub shown_size: [u32; 2],
    /// Milliseconds of the graphics card for the last scenes, if it is measured.
    pub cost: Cost,
}

/// What drawing cost the processor, in seconds.
#[derive(Default, Clone, Copy, Debug)]
pub struct Cost {
    pub sorting: f64,
    pub handing: f64,
    pub shapes: u64,
    pub entries: u64,
    pub tiles: u64,
}

fn entry(binding: u32, ty: wgpu::BufferBindingType, moves: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: moves,
            min_binding_size: None,
        },
        count: None,
    }
}

const READ: wgpu::BufferBindingType = wgpu::BufferBindingType::Storage { read_only: true };
const WRITTEN: wgpu::BufferBindingType = wgpu::BufferBindingType::Storage { read_only: false };

#[cfg(not(target_arch = "wasm32"))]
fn instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle().with_env())
}

impl Gpu {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> Result<Self, String> {
        pollster::block_on(Self::open(&instance()))
    }

    pub async fn open(instance: &wgpu::Instance) -> Result<Self, String> {
        let options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        };
        let adapter = instance.request_adapter(&options).await;
        let adapter = adapter.map_err(|e| e.to_string())?;
        let info = adapter.get_info();
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("nostyra-ps2"),
            ..Default::default()
        };
        let device = adapter.request_device(&descriptor).await;
        let (device, queue) = device.map_err(|e| e.to_string())?;
        let name = format!("{} ({:?})", info.name, info.backend);
        Ok(Self::with_device(device, queue, name))
    }

    fn with_device(device: wgpu::Device, queue: wgpu::Queue, name: String) -> Self {
        let uniform = wgpu::BufferBindingType::Uniform;
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries,
            })
        };
        let draw_layout = layout(&[
            entry(0, uniform, true),
            entry(1, WRITTEN, false),
            entry(2, READ, false),
            entry(3, READ, false),
            entry(4, READ, false),
            entry(5, READ, false),
            entry(6, READ, false),
            entry(7, READ, false),
        ]);
        let work_layout = layout(&[
            entry(0, uniform, true),
            entry(1, WRITTEN, false),
            entry(2, WRITTEN, false),
        ]);
        let show_layout = layout(&[
            entry(0, uniform, true),
            entry(1, READ, false),
            entry(2, WRITTEN, false),
        ]);
        // The colours of uploads are read only, but share the layout with copies.
        let upload = shader::upload().replace("read> data", "read_write> data");
        let make = |code: &str, layout, name| pipeline(&device, code, layout, name);
        let (copy, show) = (shader::copy(), shader::show());
        let pipelines = Pipelines {
            blocks: make(&upload, &work_layout, "blocks"),
            parts: make(&upload, &work_layout, "parts"),
            take: make(&copy, &work_layout, "take"),
            put: make(&copy, &work_layout, "put"),
            show: make(&show, &show_layout, "show"),
            draw: HashMap::new(),
        };
        let growing = |label| Growing::new(&device, label);
        let buffers = Buffers {
            memory: storage(&device, "memory", WORDS as u64 * 4),
            uniforms: growing("uniforms"),
            corners: growing("corners"),
            shapes: growing("shapes"),
            looks: growing("looks"),
            palettes: growing("palettes"),
            lists: growing("lists"),
            data: growing("data"),
            between: storage(&device, "between", MOVED),
            copied: storage(&device, "copied", WORDS as u64 * 4),
            shown: storage(&device, "shown", SHOWN),
        };
        Self {
            draw_layout,
            work_layout,
            show_layout,
            pipelines,
            buffers,
            bins: Bins::default(),
            shown_size: [0; 2],
            cost: Cost::default(),
            device,
            queue,
            name,
        }
    }

    /// Waits until everything is drawn.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }

    /// The picture on the television, as RGBA.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_shown(&self) -> Option<Vec<u8>> {
        let [width, height] = self.shown_size;
        let size = u64::from(width * height) * 4;
        if size == 0 {
            return None;
        }
        self.fetch(&self.buffers.shown, &[(0, size)], size)
    }

    /// Puts ranges of a buffer one behind the other and waits for them.
    #[cfg(not(target_arch = "wasm32"))]
    fn fetch(&self, from: &wgpu::Buffer, ranges: &[(u64, u64)], size: u64) -> Option<Vec<u8>> {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fetched"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut to = 0;
        for (at, count) in ranges {
            encoder.copy_buffer_to_buffer(from, *at, &buffer, to, *count);
            to += count;
        }
        self.queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        self.wait();
        let data = buffer.get_mapped_range(..).ok()?;
        Some(data.to_vec())
    }

    fn group(&self, layout: &wgpu::BindGroupLayout, buffers: &[&wgpu::Buffer]) -> wgpu::BindGroup {
        let entries: Vec<_> = buffers
            .iter()
            .enumerate()
            .map(|(i, buffer)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer,
                    offset: 0,
                    size: (i == 0).then(|| std::num::NonZeroU64::new(BLOCK)).flatten(),
                }),
            })
            .collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &entries,
        })
    }
}

fn pipeline(
    device: &wgpu::Device,
    code: &str,
    layout: &wgpu::BindGroupLayout,
    name: &str,
) -> wgpu::ComputePipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(name),
        source: wgpu::ShaderSource::Wgsl(code.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(name),
        layout: Some(&layout),
        module: &module,
        entry_point: Some(name),
        compilation_options: Default::default(),
        cache: None,
    })
}

fn words(out: &mut Vec<u8>, words: &[u32]) {
    out.extend(words.iter().flat_map(|word| word.to_le_bytes()));
}

fn corner_bytes(corners: &[Corner]) -> Vec<u8> {
    let mut out = Vec::with_capacity(corners.len() * 32);
    for c in corners {
        let numbers = [c.s, c.t, c.q, c.fog].map(f32::to_bits);
        words(&mut out, &[c.x as u32, c.y as u32, c.z, c.rgba]);
        words(&mut out, &numbers);
    }
    out
}

fn look_bytes(looks: &[Look]) -> Vec<u8> {
    let mut out = Vec::with_capacity(looks.len() * LOOK_WORDS * 4);
    for l in looks {
        words(
            &mut out,
            &[
                l.flags, l.test, l.alpha, l.fix, l.mask, l.texture, l.format, l.size,
            ],
        );
        words(&mut out, &l.clamp);
        words(&mut out, &[l.texa, l.fogcol, l.palette, l.filter, l.lod]);
        words(&mut out, &l.mips);
        words(&mut out, &l.dimx);
        words(&mut out, &[l.spare]);
    }
    out
}

/// One call of a compute shader, with everything it needs already in the buffers.
struct Step<'a> {
    pipeline: &'a wgpu::ComputePipeline,
    group: &'a wgpu::BindGroup,
    uniform: u32,
    size: [u32; 2],
}

/// The bytes of a set of pages: beginning and length, neighbours joined.
fn ranges(pages: &Pages) -> Vec<(u64, u64)> {
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    for page in (0..PAGES).filter(|page| pages.has(*page as u32)) {
        let at = (page * PAGE_BYTES) as u64;
        match ranges.last_mut() {
            Some((start, size)) if *start + *size == at => *size += PAGE_BYTES as u64,
            _ => ranges.push((at, PAGE_BYTES as u64)),
        }
    }
    ranges
}

/// Fills the uniform blocks of a scene.
#[derive(Default)]
struct Blocks(Vec<u8>);

impl Blocks {
    fn add(&mut self, block: &[u32]) -> u32 {
        let at = self.0.len();
        words(&mut self.0, block);
        self.0.resize(at + BLOCK as usize, 0);
        at as u32
    }
}

/// What a piece of work comes down to, before the bind groups exist.
enum Planned {
    /// Keeps a copy of pages.
    Copy(Pages),
    Draw(Kind, u32, u32),
    Blocks(u32, u32),
    Parts(u32, u32),
    Move(u32, [u32; 2]),
    Show(u32, [u32; 2]),
}

impl Gpu {
    fn plan(&mut self, scene: &Scene, blocks: &mut Blocks, data: &mut Vec<u32>) -> Vec<Planned> {
        let mut planned = Vec::new();
        for work in &scene.work {
            match work {
                Work::Pass(pass) => {
                    let Tiles { mut first, count } = self.bins.add(pass, &scene.corners);
                    let target = pass.target;
                    let own = !pass.own.is_empty();
                    let kind = Kind::of(target.format, target.depth_format, own);
                    if own {
                        planned.push(Planned::Copy(pass.own));
                    }
                    let end = first + count;
                    while first < end {
                        let count = (end - first).min(MOST_GROUPS);
                        let block = blocks.add(&[
                            target.frame * 32,
                            target.width,
                            target.format,
                            target.depth * 32,
                            target.depth_format,
                            target.depth_used.into(),
                            first,
                            0,
                        ]);
                        planned.push(Planned::Draw(kind, block, count));
                        first += count;
                    }
                }
                Work::Upload(upload) => plan_upload(upload, blocks, data, &mut planned),
                Work::Move(Move { from, to, size, .. }) => {
                    let block = blocks.add(&[
                        from[0], from[1], from[2], from[3], from[4], to[0], to[1], to[2], to[3],
                        to[4], size[0], size[1],
                    ]);
                    planned.push(Planned::Move(block, size.map(|size| size.div_ceil(8))));
                }
                Work::Show(show) => {
                    self.shown_size = [show.width, show.height];
                    let block = blocks.add(&show_block(show));
                    planned.push(Planned::Show(
                        block,
                        self.shown_size.map(|size| size.div_ceil(8)),
                    ));
                }
            }
        }
        planned
    }

    fn list_bytes(&self) -> Vec<u8> {
        let mut lists =
            Vec::with_capacity(self.bins.tiles.len() * 16 + self.bins.entries.len() * 4);
        let first = self.bins.tiles.len() as u32 * 4;
        for [place, entry, count, spare] in &self.bins.tiles {
            words(&mut lists, &[*place, entry + first, *count, *spare]);
        }
        words(&mut lists, &self.bins.entries);
        lists
    }
}

fn show_block(show: &Show) -> Vec<u32> {
    let mut block = vec![show.pmode, show.background, show.width, show.height];
    for c in &show.circuits {
        block.extend([c.base, c.width, c.format, u32::from(c.size[0] > 0)]);
        block.extend([c.from[0], c.from[1], c.at[0] as u32, c.at[1] as u32]);
        block.extend([c.size[0], c.size[1], 0, 0]);
    }
    block
}

fn plan_upload(
    upload: &Upload,
    blocks: &mut Blocks,
    data: &mut Vec<u32>,
    planned: &mut Vec<Planned>,
) {
    if !upload.blocks.is_empty() {
        let count = upload.blocks.len() as u32;
        let first = data.len() as u32;
        data.extend_from_slice(&upload.blocks);
        data.extend_from_slice(&upload.words);
        let block = blocks.add(&[first, count, first + count, 0]);
        planned.push(Planned::Blocks(block, count));
    }
    for parts in upload.parts.chunks(MOST_GROUPS as usize * 64) {
        let (first, count) = (data.len() as u32, parts.len() as u32);
        data.extend(parts.iter().flatten());
        let block = blocks.add(&[first, count, 0, 0]);
        planned.push(Planned::Parts(block, count.div_ceil(64)));
    }
}

impl Chip for Gpu {
    fn draw(&mut self, scene: Scene) {
        let begun = now();
        self.bins.clear();
        let mut blocks = Blocks::default();
        let mut data = Vec::new();
        let planned = self.plan(&scene, &mut blocks, &mut data);
        let sorted = now();
        for step in &planned {
            if let Planned::Draw(kind, ..) = step {
                self.pipelines.draw.entry(*kind).or_insert_with(|| {
                    pipeline(
                        &self.device,
                        &shader::draw(*kind),
                        &self.draw_layout,
                        "draw",
                    )
                });
            }
        }
        let mut shapes = Vec::with_capacity(self.bins.shapes.len() * PREPARED_WORDS * 4);
        for shape in &self.bins.shapes {
            words(&mut shapes, &shape.words());
        }
        let lists = self.list_bytes();
        let mut sent = Vec::with_capacity(data.len() * 4);
        words(&mut sent, &data);
        let mut palettes = Vec::with_capacity(scene.palettes.len() * 4);
        words(&mut palettes, &scene.palettes);
        let (device, queue, to) = (&self.device, &self.queue, &mut self.buffers);
        to.uniforms.fill(device, queue, &blocks.0);
        to.corners
            .fill(device, queue, &corner_bytes(&scene.corners));
        to.shapes.fill(device, queue, &shapes);
        to.looks.fill(device, queue, &look_bytes(&scene.looks));
        to.palettes.fill(device, queue, &palettes);
        to.lists.fill(device, queue, &lists);
        to.data.fill(device, queue, &sent);

        let b = &self.buffers;
        let uniforms = &b.uniforms.buffer;
        let draw = self.group(
            &self.draw_layout,
            &[
                uniforms,
                &b.memory,
                &b.corners.buffer,
                &b.shapes.buffer,
                &b.looks.buffer,
                &b.palettes.buffer,
                &b.lists.buffer,
                &b.copied,
            ],
        );
        let upload = self.group(&self.work_layout, &[uniforms, &b.memory, &b.data.buffer]);
        let copy = self.group(&self.work_layout, &[uniforms, &b.memory, &b.between]);
        let show = self.group(&self.show_layout, &[uniforms, &b.memory, &b.shown]);

        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut pass = encoder
            .begin_compute_pass(&Default::default())
            .forget_lifetime();
        let pipelines = &self.pipelines;
        for step in planned {
            let mut run = |step: Step| {
                pass.set_pipeline(step.pipeline);
                pass.set_bind_group(0, step.group, &[step.uniform]);
                pass.dispatch_workgroups(step.size[0], step.size[1], 1);
            };
            let (pipeline, group, uniform, size) = match step {
                Planned::Copy(pages) => {
                    drop(pass);
                    for (at, size) in ranges(&pages) {
                        encoder.copy_buffer_to_buffer(&b.memory, at, &b.copied, at, size);
                    }
                    pass = encoder
                        .begin_compute_pass(&Default::default())
                        .forget_lifetime();
                    continue;
                }
                Planned::Draw(kind, block, count) => {
                    (&pipelines.draw[&kind], &draw, block, [count, 1])
                }
                Planned::Blocks(block, count) => (&pipelines.blocks, &upload, block, [count, 1]),
                Planned::Parts(block, count) => (&pipelines.parts, &upload, block, [count, 1]),
                Planned::Move(block, size) => {
                    run(Step {
                        pipeline: &pipelines.take,
                        group: &copy,
                        uniform: block,
                        size,
                    });
                    (&pipelines.put, &copy, block, size)
                }
                Planned::Show(block, size) => (&pipelines.show, &show, block, size),
            };
            run(Step {
                pipeline,
                group,
                uniform,
                size,
            });
        }
        drop(pass);
        self.queue.submit([encoder.finish()]);
        self.cost.sorting += sorted - begun;
        self.cost.handing += now() - sorted;
        self.cost.shapes += self.bins.shapes.len() as u64;
        self.cost.entries += self.bins.entries.len() as u64;
        self.cost.tiles += self.bins.tiles.len() as u64;
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn read(&mut self, pages: &Pages, memory: &mut [u32]) -> bool {
        let list: Vec<usize> = (0..PAGES).filter(|page| pages.has(*page as u32)).collect();
        let ranges = ranges(pages);
        let size = (list.len() * PAGE_BYTES) as u64;
        let Some(bytes) = self.fetch(&self.buffers.memory, &ranges, size) else {
            return false;
        };
        for (page, bytes) in list.iter().zip(bytes.as_chunks::<PAGE_BYTES>().0) {
            let from = page * PAGE_BYTES / 4;
            for (word, bytes) in memory[from..].iter_mut().zip(bytes.as_chunks::<4>().0) {
                *word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            }
        }
        true
    }

    /// A page cannot wait for the graphics card.
    #[cfg(target_arch = "wasm32")]
    fn read(&mut self, _: &Pages, _: &mut [u32]) -> bool {
        false
    }
}

//! The core in a web page. A page's thread must never wait: the graphics card has to be
//! there before the game starts, and what it answers for a saved state comes later. There
//! are no other threads, so everything is drawn at once.

use std::cell::RefCell;

use wasm_bindgen::prelude::*;
use web_sys::OffscreenCanvas;

use crate::gs::gpu::{instance, Gpu};
use crate::gs::memory::Pages;
use crate::gs::scene::{Scene, Work};
use crate::gs::Chip;

/// Shows the picture, which is a list of colours, in the size that it has.
const SHADER: &str = r"
@group(0) @binding(0) var<storage, read> picture: array<u32>;
@group(0) @binding(1) var<uniform> size: vec4<u32>;
@vertex fn corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
  return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
@fragment fn show(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
  let place = vec2<u32>(at.xy);
  return vec4<f32>(unpack4x8unorm(picture[place.y * size.x + place.x]).xyz, 1.0);
}
";

/// The canvas that every picture goes to.
struct Screen {
    surface: wgpu::Surface<'static>,
    settings: wgpu::SurfaceConfiguration,
    size: wgpu::Buffer,
    group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    /// A picture went to the canvas since `web_drew` was asked last.
    drew: bool,
}

/// The graphics card and the canvas, since `web_prepare`.
type Parts = Option<(Gpu, Screen)>;

thread_local! {
    static PARTS: RefCell<Parts> = const { RefCell::new(None) };
}

fn parts<T>(work: impl FnOnce(&mut Gpu, &mut Screen) -> T) -> Option<T> {
    PARTS.with_borrow_mut(|parts| parts.as_mut().map(|(gpu, screen)| work(gpu, screen)))
}

/// Gets a graphics card that draws on `canvas`. To be called before the game starts. The
/// second number is for cores that draw larger than their console.
#[wasm_bindgen]
pub async fn web_prepare(canvas: OffscreenCanvas, _scale: u32) -> Result<(), String> {
    let instance = instance();
    let surface = instance
        .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas))
        .map_err(|e| e.to_string())?;
    let (gpu, adapter) = Gpu::open(&instance).await?;
    let screen = Screen::new(&gpu, surface, &adapter).ok_or("The canvas cannot be used.")?;
    PARTS.set(Some((gpu, screen)));
    Ok(())
}

/// Waits for what a saved state needs from the graphics card: when `web_save_state` gave
/// nothing, it does so after this, unless the game went on.
#[wasm_bindgen]
pub async fn web_state_ready() {
    if let Some(answers) = parts(|gpu, _| gpu.answers_come()) {
        answers.await;
    }
}

/// Whether the canvas has a new picture since the last time. It is there until the page
/// lets the browser go on.
#[wasm_bindgen]
pub fn web_drew() -> bool {
    parts(|_, screen| std::mem::take(&mut screen.drew)).unwrap_or_default()
}

fn layout_entry(binding: u32, ty: wgpu::BufferBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl Screen {
    fn new(gpu: &Gpu, surface: wgpu::Surface<'static>, adapter: &wgpu::Adapter) -> Option<Self> {
        let mut settings = surface.get_default_config(adapter, 640, 448)?;
        // Not the size of any picture: the first one brings its own.
        settings.width = 0;
        let device = &gpu.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                layout_entry(0, wgpu::BufferBindingType::Storage { read_only: true }),
                layout_entry(1, wgpu::BufferBindingType::Uniform),
            ],
        });
        let whole = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let size = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screen"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: gpu.picture().as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: size.as_entire_binding(),
                },
            ],
        });
        let pipeline = pipeline(device, &whole, settings.format);
        Some(Self {
            surface,
            settings,
            size,
            group,
            pipeline,
            drew: false,
        })
    }

    /// Puts the picture of the television on the canvas, which gets its size.
    fn show(&mut self, gpu: &Gpu) {
        let [width, height] = gpu.shown_size;
        if width * height == 0 {
            return;
        }
        if [self.settings.width, self.settings.height] != [width, height] {
            (self.settings.width, self.settings.height) = (width, height);
            self.surface.configure(&gpu.device, &self.settings);
            let size = [width, height, 0, 0].map(u32::to_le_bytes).concat();
            gpu.queue.write_buffer(&self.size, 0, &size);
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(frame);
        self.drew = true;
    }
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("screen"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("screen"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("corner"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("show"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// What `drawing::Drawing` is elsewhere, without a thread. A page has one: its parts are
/// where they cannot be given to another thread by mistake.
pub struct Drawing(());

impl Drawing {
    /// Draws with what `web_prepare` got.
    pub fn new() -> Option<Self> {
        parts(|_, _| Self(()))
    }
}

/// Size and shape of the picture on the television.
pub fn shown() -> Option<([usize; 2], f32)> {
    parts(|gpu, _| (gpu.shown_size.map(|n| n as usize), gpu.shown_shape))
}

impl Chip for Drawing {
    fn draw(&mut self, scene: Scene) {
        parts(|gpu, screen| {
            let shows = scene.work.iter().any(|w| matches!(w, Work::Show(_)));
            gpu.draw(scene);
            if shows {
                screen.show(gpu);
            }
        });
    }

    fn read(&mut self, _: &Pages) -> Option<Vec<u8>> {
        None
    }

    fn ask(&mut self, pages: &Pages) {
        parts(|gpu, _| gpu.ask(pages));
    }

    fn forget(&mut self) {
        parts(|gpu, _| gpu.forget());
    }

    fn answer(&mut self) -> Option<(Pages, Option<Vec<u8>>)> {
        parts(|gpu, _| gpu.answer()).flatten()
    }
}

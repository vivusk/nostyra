//! The core in a web page. A page's thread must never wait: the graphics chip has to be
//! there before the game starts, and what comes back from it for a saved state comes
//! later. There are no other threads, so everything is drawn at once.

use std::cell::RefCell;
use std::sync::PoisonError;

use wasm_bindgen::prelude::*;
use web_sys::OffscreenCanvas;

use crate::gpu::{full_screen, instance, Gpu};
use crate::gpu_pictures::Pictures;
use crate::player::Kept;
use crate::scene::Scene;

/// Shows pictures in the size that they have.
const SHADER: &str = r"
@group(0) @binding(0) var picture: texture_2d<f32>;
@vertex fn corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
  return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
@fragment fn show(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
  return vec4<f32>(textureLoad(picture, vec2<i32>(at.xy), 0).xyz, 1.0);
}
";

/// The canvas that every picture goes to.
struct Screen {
    surface: wgpu::Surface<'static>,
    settings: wgpu::SurfaceConfiguration,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    /// A picture went to the canvas since `web_drew` was asked last.
    drew: bool,
}

/// The graphics chip and the canvas, since `web_prepare`.
type Parts = Option<(Gpu, Screen)>;
/// Pictures for a state on their way: which moment they are of, and where they go.
type Wanted = Option<(u64, Pictures, Kept)>;

thread_local! {
    static PARTS: RefCell<Parts> = const { RefCell::new(None) };
    static WANTED: RefCell<Wanted> = const { RefCell::new(None) };
}

/// Gets a graphics chip that draws on `canvas`, in so many times the console's own
/// resolution. To be called before the game starts.
#[wasm_bindgen]
pub async fn web_prepare(canvas: OffscreenCanvas, scale: u32) -> Result<(), String> {
    let instance = instance();
    let surface = instance
        .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas))
        .map_err(|e| e.to_string())?;
    let (gpu, adapter) = Gpu::open(&instance, scale).await?;
    let screen = Screen::new(&gpu, surface, &adapter).ok_or("The canvas cannot be used.")?;
    PARTS.set(Some((gpu, screen)));
    Ok(())
}

/// Waits for what a saved state needs from the graphics chip: when `web_save_state` gave
/// nothing, it does so after this, unless the game went on.
#[wasm_bindgen]
pub async fn web_state_ready() {
    if let Some((moment, pictures, kept)) = WANTED.take() {
        let bytes = pictures.bytes().await;
        *kept.lock().unwrap_or_else(PoisonError::into_inner) = Some((moment, bytes.into()));
    }
}

/// Whether the canvas has a new picture since the last time. It is there until the page
/// lets the browser go on.
#[wasm_bindgen]
pub fn web_drew() -> bool {
    parts(|_, screen| std::mem::take(&mut screen.drew)).unwrap_or_default()
}

/// See `web_state_ready`.
pub fn want(moment: u64, pictures: Pictures, kept: Kept) {
    WANTED.set(Some((moment, pictures, kept)));
}

impl Screen {
    fn new(gpu: &Gpu, surface: wgpu::Surface<'static>, adapter: &wgpu::Adapter) -> Option<Self> {
        let mut settings = surface.get_default_config(adapter, 640, 480)?;
        // Not the size of any picture: the first one brings its own.
        settings.width = 0;
        let device = &gpu.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let whole = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("screen"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let writes = wgpu::ColorWrites::ALL;
        let format = settings.format;
        let pipeline = full_screen(device, &whole, &module, "show", None, (format, writes));
        Some(Self {
            surface,
            settings,
            layout,
            pipeline,
            drew: false,
        })
    }

    /// Puts the picture of the television on the canvas, which gets its size.
    fn show(&mut self, gpu: &Gpu) {
        let Some(picture) = gpu.shown() else { return };
        let [width, height] = gpu.shown_size;
        if [self.settings.width, self.settings.height] != [width, height] {
            (self.settings.width, self.settings.height) = (width, height);
            self.surface.configure(&gpu.device, &self.settings);
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            _ => return,
        };
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&picture.view),
            }],
        });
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
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(frame);
        self.drew = true;
    }
}

/// What `drawing::Drawing` is elsewhere, without a thread. A page has one: its parts are
/// where they cannot be given to another thread by mistake.
pub struct Drawing(());

fn parts<T>(work: impl FnOnce(&mut Gpu, &mut Screen) -> T) -> Option<T> {
    PARTS.with_borrow_mut(|parts| parts.as_mut().map(|(gpu, screen)| work(gpu, screen)))
}

impl Drawing {
    /// Draws with what `web_prepare` got.
    pub fn new() -> Option<Self> {
        parts(|_, _| Self(()))
    }

    pub fn draw(&self, scene: Scene) -> bool {
        let drawn = parts(|gpu, screen| {
            gpu.draw(&scene);
            if scene.shows() {
                screen.show(gpu);
            }
        });
        drawn.is_some()
    }

    /// Shows a picture that the machine made by itself.
    pub fn show_pixels(&self, pixels: &[u32], size: [usize; 2]) {
        let colours = pixels.iter().map(|pixel| pixel.to_be_bytes());
        let bytes: Vec<u8> = colours.flat_map(|[_, r, g, b]| [r, g, b, 0xFF]).collect();
        parts(|gpu, screen| {
            gpu.show_pixels(&bytes, size.map(|n| n as u32));
            screen.show(gpu);
        });
    }

    pub fn shown_size(&self) -> [usize; 2] {
        parts(|gpu, _| gpu.shown_size.map(|n| n as usize)).unwrap_or_default()
    }

    pub fn ask<T>(&self, work: impl FnOnce(&mut Gpu) -> T) -> Option<T> {
        parts(|gpu, _| work(gpu))
    }
}

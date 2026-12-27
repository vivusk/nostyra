//! Makes the pipelines of draws, several at a time. A pipeline takes a driver some
//! milliseconds, and a new place in a game wants a dozen of them at once.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::JoinHandle;

use crate::gpu_pipelines::{attributes, depth_state, target};
use crate::scene::{Raster, ShaderKey, VERTEX_HEAD};
use crate::shader;
use crate::wide::CORNER;

/// What a pipeline is made of.
pub type Place = (Arc<ShaderKey>, Raster);

#[derive(Default)]
struct State {
    /// Those that a draw waits for stand in front.
    waiting: VecDeque<Place>,
    /// Waiting, in work or done.
    ordered: HashSet<Place>,
    done: Vec<(Place, wgpu::RenderPipeline)>,
    modules: HashMap<Arc<ShaderKey>, Arc<OnceLock<wgpu::ShaderModule>>>,
    closed: bool,
    /// Making one of them broke off: nobody waits for it any more.
    failed: bool,
}

struct Shared {
    device: wgpu::Device,
    layout: wgpu::PipelineLayout,
    state: Mutex<State>,
    changed: Condvar,
}

/// Tells the others when the work breaks off.
struct Watch<'a>(&'a Shared);

impl Drop for Watch<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.state().failed = true;
            self.0.changed.notify_all();
        }
    }
}

pub struct Workshop {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes one of the waiting pipelines; gives the lock back afterwards.
    fn work<'a>(&'a self, mut state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        let Some(place) = state.waiting.pop_front() else {
            return state;
        };
        let module = state.modules.entry(place.0.clone()).or_default().clone();
        drop(state);
        let _watch = Watch(self);
        let module = module.get_or_init(|| {
            let source = shader::source(&place.0);
            self.device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: None,
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                })
        });
        let pipeline = pipeline(&self.device, &self.layout, module, &place);
        let mut state = self.state();
        state.done.push((place, pipeline));
        self.changed.notify_all();
        state
    }
}

impl Workshop {
    pub fn new(device: &wgpu::Device, layout: &wgpu::PipelineLayout) -> Self {
        #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
        let shared = Arc::new(Shared {
            device: device.clone(),
            layout: layout.clone(),
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        let workers = Self::workers(&shared);
        Self { shared, workers }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn workers(shared: &Arc<Shared>) -> Vec<JoinHandle<()>> {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        (0..threads.saturating_sub(2).min(8))
            .filter_map(|_| {
                let shared = shared.clone();
                let work = move || {
                    let mut state = shared.state();
                    while !state.closed {
                        state = if state.waiting.is_empty() {
                            shared.wait(state)
                        } else {
                            shared.work(state)
                        };
                    }
                };
                std::thread::Builder::new()
                    .name("shaders".into())
                    .spawn(work)
                    .ok()
            })
            .collect()
    }

    /// A browser gives no threads: `get` does all the work.
    #[cfg(target_arch = "wasm32")]
    fn workers(_: &Arc<Shared>) -> Vec<JoinHandle<()>> {
        Vec::new()
    }

    /// Makes these when there is time.
    pub fn order(&self, places: Vec<Place>) {
        let mut state = self.shared.state();
        for place in places {
            if state.ordered.insert(place.clone()) {
                state.waiting.push_back(place);
            }
        }
        self.shared.changed.notify_all();
    }

    /// Waits until all of these are there, and helps. Gives everything that is done.
    pub fn get(&self, places: &HashSet<Place>) -> Vec<(Place, wgpu::RenderPipeline)> {
        let mut state = self.shared.state();
        for place in places {
            // One that is neither new nor waiting is in work.
            let at = state.waiting.iter().position(|p| p == place);
            if state.ordered.insert(place.clone()) || at.is_some() {
                at.map(|at| state.waiting.remove(at));
                state.waiting.push_front(place.clone());
            }
        }
        self.shared.changed.notify_all();
        loop {
            let there = state
                .done
                .iter()
                .filter(|(place, _)| places.contains(place))
                .count();
            if there >= places.len() || state.failed {
                return std::mem::take(&mut state.done);
            }
            state = if state.waiting.is_empty() {
                self.shared.wait(state)
            } else {
                self.shared.work(state)
            };
        }
    }
}

impl Drop for Workshop {
    fn drop(&mut self) {
        self.shared.state().closed = true;
        self.shared.changed.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    (shader, raster): &Place,
) -> wgpu::RenderPipeline {
    let coordinates = shader.coordinates as usize;
    let wide = shader.wide != 0;
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: (VERTEX_HEAD + 8 * coordinates + if wide { CORNER } else { 0 })
                    as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes(coordinates, wide),
            })],
        },
        primitive: wgpu::PrimitiveState {
            front_face: wgpu::FrontFace::Cw,
            cull_mode: match raster.cull {
                1 => Some(wgpu::Face::Back),
                2 => Some(wgpu::Face::Front),
                _ => None,
            },
            ..Default::default()
        },
        depth_stencil: Some(depth_state(raster)),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("pixel"),
            compilation_options: Default::default(),
            targets: &[Some(target(raster))],
        }),
        multiview_mask: None,
        cache: None,
    })
}

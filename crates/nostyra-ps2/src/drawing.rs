//! Draws on a thread of its own, so that the machine and its sound go on while the
//! graphics driver is busy.

use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};

use crate::gs::gpu::Gpu;
use crate::gs::memory::Pages;
use crate::gs::scene::{Scene, Work};
use crate::gs::Chip;

/// Scenes that may wait for the drawing. More would only make the picture late; fewer
/// would stop the machine whenever a new shader is made.
const WAITING: usize = 5;

enum Job {
    Scene(Scene),
    /// Something else to do between two scenes.
    Other(Box<dyn FnOnce(&mut Gpu) + Send>),
}

/// A picture as the frontend wants it.
pub struct Shown {
    pub pixels: Vec<u32>,
    pub size: [usize; 2],
    /// Width by height on the television.
    pub shape: f32,
}

/// The newest picture, if nobody took it yet.
pub type Newest = Arc<Mutex<Option<Shown>>>;

/// The graphics card's end of the machine. The thread ends with it.
pub struct Drawing(SyncSender<Job>);

fn show(gpu: &Gpu, newest: &Newest) {
    let Some(bytes) = gpu.read_shown() else {
        return;
    };
    let colours = bytes.as_chunks::<4>().0.iter();
    let shown = Shown {
        pixels: colours
            .map(|&[r, g, b, _]| u32::from_be_bytes([0, r, g, b]))
            .collect(),
        size: gpu.shown_size.map(|n| n as usize),
        shape: gpu.shown_shape,
    };
    *newest.lock().unwrap_or_else(PoisonError::into_inner) = Some(shown);
}

impl Drawing {
    pub fn new(mut gpu: Gpu, newest: Newest) -> std::io::Result<Self> {
        let (jobs, waiting) = sync_channel(WAITING);
        std::thread::Builder::new()
            .name("drawing".into())
            .spawn(move || {
                for job in waiting {
                    match job {
                        Job::Scene(scene) => {
                            let shows = scene.work.iter().any(|w| matches!(w, Work::Show(_)));
                            gpu.draw(scene);
                            if shows {
                                show(&gpu, &newest);
                            }
                        }
                        Job::Other(work) => work(&mut gpu),
                    }
                }
            })?;
        Ok(Self(jobs))
    }

    /// Does something with the graphics card after everything handed over so far, and
    /// waits for the answer. None when the drawing broke off.
    fn ask_card<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Gpu) -> T + Send + 'static,
    ) -> Option<T> {
        let (answer, answered) = sync_channel(1);
        let job = Job::Other(Box::new(move |gpu| {
            let _ = answer.send(work(gpu));
        }));
        self.0.send(job).ok()?;
        answered.recv().ok()
    }
}

impl Chip for Drawing {
    fn draw(&mut self, scene: Scene) {
        // Without the thread there is no picture; the machine goes on.
        let _ = self.0.send(Job::Scene(scene));
    }

    fn read(&mut self, pages: &Pages) -> Option<Vec<u8>> {
        let pages = *pages;
        self.ask_card(move |gpu| gpu.read(&pages)).flatten()
    }

    fn ask(&mut self, _: &Pages) {}

    fn answer(&mut self) -> Option<(Pages, Option<Vec<u8>>)> {
        None
    }
}

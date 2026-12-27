//! Draws on a thread of its own, so that the machine and its sound go on while the
//! graphics driver is busy.

use std::sync::mpsc::{sync_channel, SyncSender};
use std::thread::JoinHandle;

use crate::gpu::Gpu;
use crate::scene::Scene;

/// Fields that may wait for the drawing. More would only make the picture late; fewer
/// would stop the machine whenever a new shader is made.
const WAITING: usize = 5;

pub struct Drawing {
    scenes: SyncSender<Scene>,
    thread: JoinHandle<Gpu>,
}

impl Drawing {
    /// `shown` is called on the drawing's thread after every field that showed a picture.
    pub fn new(
        mut gpu: Gpu,
        mut shown: impl FnMut(&mut Gpu) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (scenes, waiting) = sync_channel::<Scene>(WAITING);
        let thread = std::thread::Builder::new()
            .name("drawing".into())
            .spawn(move || {
                for scene in waiting {
                    let shows = scene.shows();
                    gpu.draw(&scene);
                    if shows {
                        shown(&mut gpu);
                    }
                }
                gpu
            })?;
        Ok(Self { scenes, thread })
    }

    /// Hands over what a field needs drawn. False when the drawing broke off.
    pub fn draw(&self, scene: Scene) -> bool {
        self.scenes.send(scene).is_ok()
    }

    /// Waits for the last picture.
    pub fn finish(self) -> Option<Gpu> {
        drop(self.scenes);
        self.thread.join().ok()
    }
}

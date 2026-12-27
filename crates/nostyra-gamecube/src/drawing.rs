//! Draws on a thread of its own, so that the machine and its sound go on while the
//! graphics driver is busy.

use std::sync::mpsc::{sync_channel, SyncSender};
use std::thread::JoinHandle;

use crate::gpu::Gpu;
use crate::scene::Scene;

/// Fields that may wait for the drawing. More would only make the picture late; fewer
/// would stop the machine whenever a new shader is made.
const WAITING: usize = 5;

enum Job {
    Scene(Scene),
    /// Something else to do between two fields.
    Other(Box<dyn FnOnce(&mut Gpu) + Send>),
}

pub struct Drawing {
    jobs: SyncSender<Job>,
    thread: JoinHandle<Gpu>,
}

impl Drawing {
    /// `shown` is called on the drawing's thread after every field that showed a picture.
    pub fn new(
        mut gpu: Gpu,
        mut shown: impl FnMut(&mut Gpu) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (jobs, waiting) = sync_channel(WAITING);
        let thread = std::thread::Builder::new()
            .name("drawing".into())
            .spawn(move || {
                for job in waiting {
                    match job {
                        Job::Scene(scene) => {
                            gpu.draw(&scene);
                            if scene.shows() {
                                shown(&mut gpu);
                            }
                        }
                        Job::Other(work) => work(&mut gpu),
                    }
                }
                gpu
            })?;
        Ok(Self { jobs, thread })
    }

    /// Hands over what a field needs drawn. False when the drawing broke off.
    pub fn draw(&self, scene: Scene) -> bool {
        self.jobs.send(Job::Scene(scene)).is_ok()
    }

    /// Does something with the graphics chip after all fields handed over so far, and
    /// waits for the answer: saves or restores its pictures, for example.
    pub fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Gpu) -> T + Send + 'static,
    ) -> Option<T> {
        let (answer, answered) = sync_channel(1);
        let job = Job::Other(Box::new(move |gpu| {
            let _ = answer.send(work(gpu));
        }));
        self.jobs.send(job).ok()?;
        answered.recv().ok()
    }

    /// Waits for the last picture.
    pub fn finish(self) -> Option<Gpu> {
        drop(self.jobs);
        self.thread.join().ok()
    }
}

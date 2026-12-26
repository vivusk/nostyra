//! Draws pictures on threads of its own, while the machine goes on. Without threads, the
//! picture is drawn when somebody wants to see it.
//!
//! The machine cannot tell: its memory gets the picture before anyone looks there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;

use crate::output::{write, Output};
use crate::pvr::Registers;
use crate::scene::{Scene, Target};
use crate::tile::{Painter, Work};
use crate::vram::Vram;

struct Shared {
    scene: RwLock<Scene>,
    /// Counts pictures, so that a thread knows a new one.
    number: Mutex<u64>,
    begins: Condvar,
    finished: Mutex<Finished>,
    ends: Condvar,
    quits: AtomicBool,
}

#[derive(Default)]
struct Finished {
    tiles: Vec<Output>,
    /// Memory to be used again.
    spare: Vec<Output>,
    work: Work,
    count: usize,
}

pub struct Renderer {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    painter: Painter,
    /// The picture that is not in memory yet, and its tiles.
    pending: Option<(Target, usize)>,
    pub work: Work,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// Draws tiles until there are no more.
    fn draw(&self, painter: &mut Painter) {
        let scene = self.scene.read().unwrap_or_else(PoisonError::into_inner);
        painter.shelf.clear();
        loop {
            let tiles = scene.take();
            if tiles.is_empty() {
                return;
            }
            let count = tiles.len();
            let mut spare = {
                let mut finished = lock(&self.finished);
                let keeps = finished.spare.len().saturating_sub(count);
                finished.spare.split_off(keeps)
            };
            spare.resize_with(count, Output::new);
            painter.work = Work::default();
            for (number, output) in tiles.zip(&mut spare) {
                painter.draw(&scene, &scene.tiles[number]);
                output.set(number, &scene, &painter.colors);
            }
            let mut finished = lock(&self.finished);
            finished.tiles.append(&mut spare);
            finished.count += count;
            finished.work.add(&painter.work);
            if finished.count >= scene.tiles.len() {
                self.ends.notify_all();
            }
        }
    }

    fn work(&self) {
        let mut painter = Painter::new();
        let mut last = 0;
        loop {
            {
                let mut number = lock(&self.number);
                while *number == last && !self.quits.load(Ordering::Relaxed) {
                    number = self
                        .begins
                        .wait(number)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                last = *number;
            }
            if self.quits.load(Ordering::Relaxed) {
                return;
            }
            self.draw(&mut painter);
        }
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Shared {
                scene: RwLock::new(Scene::new()),
                number: Mutex::new(0),
                begins: Condvar::new(),
                finished: Mutex::default(),
                ends: Condvar::new(),
                quits: AtomicBool::new(false),
            }),
            threads: Vec::new(),
            painter: Painter::new(),
            pending: None,
            work: Work::default(),
        }
    }

    /// Draws on so many threads besides the one that asks. Only between pictures.
    pub fn set_threads(&mut self, count: usize, vram: &mut Vram) {
        if count == self.threads.len() || cfg!(target_family = "wasm") {
            return;
        }
        self.finish(vram);
        self.stop();
        self.shared.quits.store(false, Ordering::Relaxed);
        for i in 0..count {
            let shared = Arc::clone(&self.shared);
            let thread = std::thread::Builder::new()
                .name(format!("dreamcast-draw-{i}"))
                .spawn(move || shared.work());
            // Fewer threads are only slower.
            self.threads.extend(thread);
        }
    }

    fn stop(&mut self) {
        {
            // Nobody may be about to wait.
            let _number = lock(&self.shared.number);
            self.shared.quits.store(true, Ordering::Relaxed);
            self.shared.begins.notify_all();
        }
        for thread in self.threads.drain(..) {
            // A thread that has panicked is gone, which is all that matters here.
            let _ = thread.join();
        }
    }

    /// Whether the picture that is being drawn goes to one of `size` bytes from this place.
    #[inline(always)]
    pub fn covers(&self, place: u32, size: u32) -> bool {
        self.pending
            .is_some_and(|(target, _)| target.covers(place, size))
    }

    /// Whether every picture is in memory.
    pub fn is_idle(&self) -> bool {
        self.pending.is_none()
    }

    /// Begins a picture. Gives the number of its tiles.
    pub fn begin(&mut self, registers: &Registers, vram: &mut Vram) -> u32 {
        self.finish(vram);
        let shared = &self.shared;
        let (target, tiles) = {
            let mut scene = shared.scene.write().unwrap_or_else(PoisonError::into_inner);
            scene.set(registers, vram);
            (scene.target, scene.tiles.len())
        };
        self.pending = Some((target, tiles));
        if !self.threads.is_empty() {
            *lock(&shared.number) += 1;
            shared.begins.notify_all();
        }
        tiles as u32
    }

    /// Puts the picture into memory, if there is one.
    pub fn finish(&mut self, vram: &mut Vram) {
        let Some((target, tiles)) = self.pending.take() else {
            return;
        };
        let shared = &self.shared;
        shared.draw(&mut self.painter);
        let mut finished = lock(&shared.finished);
        while finished.count < tiles {
            finished = shared
                .ends
                .wait(finished)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let finished = &mut *finished;
        write(&mut finished.tiles, &target, vram);
        finished.spare.append(&mut finished.tiles);
        finished.count = 0;
        self.work.add(&std::mem::take(&mut finished.work));
    }

    /// Somebody is about to use bytes in video memory.
    #[inline(always)]
    pub fn make_way(&mut self, place: u32, size: u32, vram: &mut Vram) {
        if self.covers(place, size) {
            self.finish(vram);
        }
    }

    /// Video memory has changed as a whole. A picture on its way is of no use any more.
    pub fn forget(&mut self, vram: &mut Vram) {
        self.finish(vram);
        let mut scene = self
            .shared
            .scene
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        scene.forget();
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.stop();
    }
}

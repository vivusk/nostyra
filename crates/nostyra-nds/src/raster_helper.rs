//! A thread that draws the 3D picture while the machine goes on, in bands from the top to the
//! bottom. When the machine needs a line that is not there yet, it draws bands itself that
//! nobody has begun, so a slow helper holds nothing up. A band looks the same whoever draws
//! it, and nothing else in the machine depends on it.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use crate::raster::Scene;
use crate::raster_band::Band;

/// What lies between the two threads.
#[derive(Default)]
struct Desk {
    scene: Option<Arc<Scene>>,
    /// Bands that nobody has begun, from the bottom to the top.
    waiting: Vec<Band>,
    /// The helper has one.
    is_drawing: bool,
    done: Vec<Band>,
    helper_waits: bool,
    machine_waits: bool,
    is_closing: bool,
    has_ended: bool,
}

#[derive(Default)]
struct Shared {
    desk: Mutex<Desk>,
    for_helper: Condvar,
    for_machine: Condvar,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Tells the machine that nobody draws any more, also after a panic.
struct End<'a>(&'a Shared);

impl Drop for End<'_> {
    fn drop(&mut self) {
        self.0.desk().has_ended = true;
        self.0.for_machine.notify_one();
    }
}

fn help(shared: &Shared) {
    let _end = End(shared);
    let mut desk = shared.desk();
    while !desk.is_closing {
        let scene = desk.scene.clone();
        let (Some(scene), Some(mut band)) = (scene, desk.waiting.pop()) else {
            desk.helper_waits = true;
            desk = shared
                .for_helper
                .wait(desk)
                .unwrap_or_else(PoisonError::into_inner);
            desk.helper_waits = false;
            continue;
        };
        desk.is_drawing = true;
        drop(desk);
        band.draw_all(&scene);
        // The machine changes the scene as soon as nobody else has it.
        drop(scene);
        desk = shared.desk();
        desk.is_drawing = false;
        desk.done.push(band);
        if desk.machine_waits {
            shared.for_machine.notify_one();
        }
    }
}

/// The thread, seen from the machine.
pub struct Helper {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Helper {
    /// `None` if there can be no other thread.
    pub fn start() -> Option<Self> {
        let shared = Arc::<Shared>::default();
        let theirs = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("nds-3d".into())
            .spawn(move || help(&theirs))
            .ok()?;
        Some(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Has the bands drawn, which come from the bottom to the top.
    pub fn draw(&self, scene: &Arc<Scene>, bands: impl Iterator<Item = Band>) {
        let mut desk = self.shared.desk();
        desk.scene = Some(Arc::clone(scene));
        desk.waiting.extend(bands);
        self.tell_helper(desk);
    }

    fn tell_helper(&self, desk: MutexGuard<'_, Desk>) {
        let waits = desk.helper_waits;
        drop(desk);
        if waits {
            self.shared.for_helper.notify_one();
        }
    }

    /// Gives a band back: the one with this line, or another one until it is there. `None` if there is nothing left.
    pub fn next_for(&self, line: usize) -> Option<Band> {
        let mut desk = self.shared.desk();
        loop {
            if let Some(band) = desk.done.pop() {
                return Some(band);
            }
            let wanted = |band: &Band| band.shown.contains(&line);
            // While the helper is at that one, there may be another one to do.
            let at = desk.waiting.iter().position(wanted).unwrap_or(0);
            if at < desk.waiting.len() {
                let mut band = desk.waiting.remove(at);
                let scene = desk.scene.clone();
                drop(desk);
                if let Some(scene) = scene {
                    band.draw_all(&scene);
                }
                return Some(band);
            }
            if !desk.is_drawing {
                return None;
            }
            desk = self.wait(desk);
        }
    }

    fn wait<'a>(&self, mut desk: MutexGuard<'a, Desk>) -> MutexGuard<'a, Desk> {
        assert!(!desk.has_ended, "the drawing thread has failed");
        desk.machine_waits = true;
        let mut desk = self
            .shared
            .for_machine
            .wait(desk)
            .unwrap_or_else(PoisonError::into_inner);
        desk.machine_waits = false;
        desk
    }

    /// Takes all bands and the scene back, drawn or not.
    pub fn recall(&self) -> Vec<Band> {
        let mut desk = self.shared.desk();
        let mut bands = std::mem::take(&mut desk.waiting);
        while desk.is_drawing {
            desk = self.wait(desk);
        }
        bands.append(&mut desk.done);
        desk.scene = None;
        bands
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let mut desk = self.shared.desk();
        desk.is_closing = true;
        self.tell_helper(desk);
        if let Some(thread) = self.thread.take() {
            // It has failed before if this is an error, and the machine has heard of it.
            let _ = thread.join();
        }
    }
}

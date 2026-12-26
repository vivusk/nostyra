//! Draws on threads of its own, while the machine goes on. Without threads, everything is drawn
//! as soon as somebody needs the result.
//!
//! The machine cuts what a program draws into passes: a pass has one target, and reads nothing
//! that it draws itself. One pass begins when the one before is finished. In a pass, chunks of
//! drawings become faces first, on any thread and in any order, then each band of rows is drawn
//! by one thread, in the order of the drawings. So the result never depends on the threads.
//!
//! The machine knows for each page of video memory the last pass that needs it, and waits for
//! that one before it touches the page.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use crate::geometry::{bake, Baked, Chunk, BAND, BANDS};
use crate::paint::Band;
use crate::target::Target;
use crate::texture::{Source, Texture};
use crate::vram::{place_of, Pages};

/// Vertices that make a chunk worth a thread's while.
const CHUNK: usize = 600;
/// Passes and vertices that may wait before the machine has to help.
const MOST_PASSES: usize = 64;
const MOST_VERTICES: usize = 200_000;

/// A part of the work.
enum Job {
    Bake(u64, usize, Chunk),
    /// Gets the textures that an earlier pass has drawn.
    Textures(u64, Vec<Arc<Texture>>),
    Band(Arc<Plan>, usize),
}

/// What all bands of a pass need.
struct Plan {
    number: u64,
    target: Target,
    chunks: Vec<Baked>,
    rows: usize,
    wide: usize,
    has_depth: bool,
    /// Rows may share their bytes, so that one thread has to draw all of them.
    is_mixed: bool,
}

struct Pass {
    number: u64,
    target: Target,
    has_depth: bool,
    rows: usize,
    wide: usize,
    /// The machine still adds to it.
    is_open: bool,
    waiting: VecDeque<(usize, Chunk)>,
    baked: Vec<Option<Baked>>,
    missing: usize,
    textures: Vec<Arc<Texture>>,
    has_textures: bool,
    bands: Option<(Arc<Plan>, VecDeque<usize>)>,
    /// Bands that are not finished.
    left: usize,
}

/// How much was done, and how long it took, for measuring.
#[derive(Clone, Copy, Default, Debug)]
pub struct Work {
    pub passes: u64,
    pub vertices: u64,
    pub faces: u64,
    pub dots: u64,
    /// In milliseconds, of all threads together.
    pub vertex_time: f64,
    pub dot_time: f64,
}

#[derive(Default)]
struct Queue {
    passes: VecDeque<Pass>,
    /// All passes up to this one are finished.
    finished: u64,
    vertices: usize,
    work: Work,
    clock: Option<fn() -> f64>,
    quits: bool,
    /// A thread has panicked, and its part of the work will never be finished.
    is_broken: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    begins: Condvar,
    ends: Condvar,
    pages: Pages,
}

fn wait<'a, T>(on: &Condvar, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
    on.wait(guard).unwrap_or_else(PoisonError::into_inner)
}

impl Queue {
    /// Something that can be done now.
    fn take(&mut self) -> Option<Job> {
        self.advance();
        if let Some(pass) = self.passes.front_mut() {
            if !pass.is_open && !pass.has_textures {
                pass.has_textures = true;
                if !pass.textures.is_empty() {
                    pass.left += 1;
                    let textures = std::mem::take(&mut pass.textures);
                    return Some(Job::Textures(pass.number, textures));
                }
            }
            if let Some((plan, bands)) = &mut pass.bands {
                if let Some(band) = bands.pop_front() {
                    return Some(Job::Band(Arc::clone(plan), band));
                }
            }
        }
        self.passes.iter_mut().find_map(|pass| {
            let (place, chunk) = pass.waiting.pop_front()?;
            Some(Job::Bake(pass.number, place, chunk))
        })
    }

    /// Whether [`Queue::take`] would find something for more than one thread.
    fn has_more(&self) -> bool {
        let first = self.passes.front();
        first.is_some_and(|pass| {
            pass.bands
                .as_ref()
                .is_some_and(|(_, bands)| !bands.is_empty())
        }) || self.passes.iter().any(|pass| !pass.waiting.is_empty())
    }

    /// Lets the first pass go to its next part, if it can.
    fn advance(&mut self) {
        while let Some(pass) = self.passes.front_mut() {
            if pass.is_open || pass.missing > 0 || pass.left > 0 {
                return;
            }
            if !pass.has_textures && !pass.textures.is_empty() {
                return;
            }
            if pass.bands.is_none() {
                let chunks: Vec<Baked> = pass.baked.drain(..).flatten().collect();
                let has = |band: &usize| chunks.iter().any(|chunk| !chunk.bins[*band].is_empty());
                let mut bands: VecDeque<usize> = (0..pass.rows.div_ceil(BAND).min(BANDS))
                    .filter(has)
                    .collect();
                let is_mixed = !pass.target.is_simple(pass.rows, pass.wide, pass.has_depth);
                if is_mixed {
                    bands.truncate(1);
                }
                pass.left = bands.len();
                let plan = Plan {
                    number: pass.number,
                    target: pass.target,
                    chunks,
                    rows: pass.rows,
                    wide: pass.wide,
                    has_depth: pass.has_depth,
                    is_mixed,
                };
                pass.bands = Some((Arc::new(plan), bands));
                if pass.left > 0 {
                    return;
                }
            }
            self.finished = pass.number;
            self.work.passes += 1;
            self.passes.pop_front();
        }
    }

    fn pass(&mut self, number: u64) -> Option<&mut Pass> {
        self.passes.iter_mut().find(|pass| pass.number == number)
    }
}

/// The bytes of a texture in video memory.
pub fn read_texture(pages: &Pages, texture: &Texture) -> Source {
    let key = &texture.key;
    let levels = key.levels.iter().take(key.count);
    levels
        .map(|level| {
            let mut bytes = vec![0; level.bytes(key.format, key.is_swizzled)];
            // Behind the end, `read` goes on at the start.
            if let Some(place) = place_of(level.address) {
                pages.read(place, &mut bytes);
            }
            bytes
        })
        .collect()
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Does one part of the work. The queue is free in the meantime.
    fn run(&self, job: Job, band: &mut Band, clock: Option<fn() -> f64>) {
        let now = || clock.map_or(0.0, |clock| clock());
        let start = now();
        match job {
            Job::Bake(number, place, chunk) => {
                let baked = bake(&chunk);
                let time = now() - start;
                let mut queue = self.queue();
                queue.work.vertex_time += time;
                queue.work.vertices += chunk.vertices as u64;
                queue.work.faces += baked.faces.len() as u64;
                queue.vertices -= chunk.vertices;
                if let Some(pass) = queue.pass(number) {
                    pass.baked[place] = Some(baked);
                    pass.missing -= 1;
                }
            }
            Job::Textures(number, textures) => {
                for texture in textures {
                    texture.complete(read_texture(&self.pages, &texture));
                }
                let mut queue = self.queue();
                if let Some(pass) = queue.pass(number) {
                    pass.left -= 1;
                }
            }
            Job::Band(plan, number) => {
                let bands = if plan.is_mixed {
                    0..plan.rows.div_ceil(BAND).min(BANDS)
                } else {
                    number..number + 1
                };
                band.dots = 0;
                for number in bands {
                    band.set(plan.wide, number * BAND);
                    let (rows, wide) = (plan.rows, plan.wide);
                    plan.target
                        .load(&self.pages, band, rows, wide, plan.has_depth);
                    for chunk in &plan.chunks {
                        band.draw(chunk);
                    }
                    plan.target
                        .store(&self.pages, band, rows, wide, plan.has_depth);
                }
                let time = now() - start;
                let mut queue = self.queue();
                queue.work.dot_time += time;
                queue.work.dots += band.dots;
                if let Some(pass) = queue.pass(plan.number) {
                    pass.left -= 1;
                }
            }
        }
    }

    fn work(&self) {
        let _end = End(self);
        let mut band = Band::new();
        let mut queue = self.queue();
        while !queue.quits {
            let finished = queue.finished;
            let job = queue.take();
            if job.is_none() || queue.finished != finished {
                self.ends.notify_all();
            }
            let Some(job) = job else {
                queue = wait(&self.begins, queue);
                continue;
            };
            if queue.has_more() {
                self.begins.notify_one();
            }
            let clock = queue.clock;
            drop(queue);
            self.run(job, &mut band, clock);
            queue = self.queue();
        }
    }
}

/// Tells the machine when a thread panics: it must not wait for that one.
struct End<'a>(&'a Shared);

impl Drop for End<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.queue().is_broken = true;
            self.0.ends.notify_all();
        }
    }
}

pub struct Renderer {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    band: Band,
    chunk: Chunk,
    /// The number of the pass that is open, or that was the last one.
    number: u64,
    is_open: bool,
    /// All passes up to this one are known to be finished.
    finished: u64,
    clock: Option<fn() -> f64>,
    /// Milliseconds for which the machine waited or drew itself.
    pub waited: f64,
}

impl Renderer {
    pub fn new(pages: Pages) -> Self {
        Self {
            shared: Arc::new(Shared {
                queue: Mutex::default(),
                begins: Condvar::new(),
                ends: Condvar::new(),
                pages,
            }),
            threads: Vec::new(),
            band: Band::new(),
            chunk: Chunk::default(),
            number: 0,
            is_open: false,
            finished: 0,
            clock: None,
            waited: 0.0,
        }
    }

    /// Draws on so many threads besides the one that asks.
    pub fn set_threads(&mut self, count: usize) {
        if count == self.threads.len() || cfg!(target_family = "wasm") {
            return;
        }
        self.finish();
        self.stop();
        self.shared.queue().quits = false;
        for i in 0..count {
            let shared = Arc::clone(&self.shared);
            let thread = std::thread::Builder::new()
                .name(format!("psp-draw-{i}"))
                .spawn(move || shared.work());
            // Fewer threads are only slower.
            self.threads.extend(thread);
        }
    }

    fn stop(&mut self) {
        self.shared.queue().quits = true;
        self.shared.begins.notify_all();
        for thread in self.threads.drain(..) {
            // A thread that has panicked is gone, which is all that matters here.
            let _ = thread.join();
        }
    }

    pub fn set_clock(&mut self, clock: Option<fn() -> f64>) {
        self.shared.queue().clock = clock;
        self.clock = clock;
    }

    pub fn work(&self) -> Work {
        self.shared.queue().work
    }

    /// Begins a pass and ends the one before.
    pub fn begin(&mut self, target: Target, rows: usize, wide: usize) -> u64 {
        self.end();
        self.number += 1;
        self.is_open = true;
        let number = self.number;
        self.shared.queue().passes.push_back(Pass {
            number,
            target,
            has_depth: false,
            rows,
            wide,
            is_open: true,
            waiting: VecDeque::new(),
            baked: Vec::new(),
            missing: 0,
            textures: Vec::new(),
            has_textures: false,
            bands: None,
            left: 0,
        });
        number
    }

    /// The pass that is open.
    pub fn open(&self) -> Option<u64> {
        self.is_open.then_some(self.number)
    }

    /// What the machine adds drawings to.
    pub fn chunk(&mut self) -> &mut Chunk {
        &mut self.chunk
    }

    /// The pass needs more than was thought.
    pub fn grow(&mut self, rows: usize, wide: usize, has_depth: bool) {
        let mut queue = self.shared.queue();
        if let Some(pass) = queue.pass(self.number) {
            pass.rows = pass.rows.max(rows);
            pass.wide = pass.wide.max(wide);
            pass.has_depth |= has_depth;
        }
    }

    /// The pass uses a texture that an earlier one draws.
    pub fn needs(&mut self, texture: Arc<Texture>) {
        let mut queue = self.shared.queue();
        if let Some(pass) = queue.pass(self.number) {
            pass.textures.push(texture);
        }
    }

    /// To be called after a drawing was added to the chunk.
    #[inline]
    pub fn added(&mut self) {
        if self.chunk.vertices >= CHUNK {
            self.send();
        }
    }

    fn send(&mut self) {
        if self.chunk.draws.is_empty() {
            return;
        }
        let chunk = std::mem::take(&mut self.chunk);
        let mut queue = self.shared.queue();
        queue.vertices += chunk.vertices;
        if let Some(pass) = queue.pass(self.number) {
            pass.waiting.push_back((pass.baked.len(), chunk));
            pass.baked.push(None);
            pass.missing += 1;
        }
        let is_much = queue.vertices > MOST_VERTICES;
        drop(queue);
        self.shared.begins.notify_one();
        if is_much {
            let start = self.now();
            self.help();
            self.waited += self.now() - start;
        }
    }

    /// Ends the pass that is open.
    pub fn end(&mut self) {
        if !self.is_open {
            return;
        }
        self.send();
        self.is_open = false;
        let mut queue = self.shared.queue();
        if let Some(pass) = queue.pass(self.number) {
            pass.is_open = false;
        }
        let is_much = queue.passes.len() > MOST_PASSES;
        drop(queue);
        self.shared.begins.notify_one();
        if self.threads.is_empty() {
            // Nobody else will do it, and later there may be more at once.
            self.wait(self.number);
        } else if is_much {
            self.wait(self.number - MOST_PASSES as u64 / 2);
        }
    }

    fn now(&self) -> f64 {
        self.clock.map_or(0.0, |clock| clock())
    }

    /// Does one part of the work, if there is one.
    fn help(&mut self) -> bool {
        let mut queue = self.shared.queue();
        let clock = queue.clock;
        let Some(job) = queue.take() else {
            return false;
        };
        if queue.has_more() {
            self.shared.begins.notify_one();
        }
        drop(queue);
        self.shared.run(job, &mut self.band, clock);
        true
    }

    /// Waits until a pass is finished, and helps.
    ///
    /// # Panics
    /// If another thread has panicked while it was drawing.
    pub fn wait(&mut self, number: u64) {
        if number <= self.finished {
            return;
        }
        if number == self.number {
            self.end();
        }
        self.shared.begins.notify_all();
        let start = self.now();
        loop {
            while self.help() {}
            let mut queue = self.shared.queue();
            queue.advance();
            self.finished = queue.finished;
            if self.finished >= number {
                self.waited += self.now() - start;
                return;
            }
            // As if it had happened on this thread.
            assert!(!queue.is_broken, "a thread that draws has panicked");
            let has_more = queue.has_more();
            let is_ready = queue
                .passes
                .front()
                .is_some_and(|pass| !pass.has_textures && !pass.textures.is_empty());
            if !has_more && !is_ready {
                drop(wait(&self.shared.ends, queue));
            }
        }
    }

    /// Whether the machine has to wait before it uses a page that this pass needs.
    #[inline(always)]
    pub fn is_pending(&self, number: u64) -> bool {
        number > self.finished
    }

    pub fn finish(&mut self) {
        self.wait(self.number);
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    #[test]
    fn nobody_waits_for_a_thread_that_has_panicked() {
        let mut renderer = Renderer::new(Pages::new());
        let number = renderer.begin(Target::default(), 16, 16);
        let shared = Arc::clone(&renderer.shared);
        if let Some(pass) = shared.queue().pass(number) {
            // Somebody has taken this and does not bring it back.
            pass.missing = 1;
        }
        let thread = std::thread::spawn(move || {
            let _end = End(&shared);
            std::thread::sleep(std::time::Duration::from_millis(20));
            panic!("on purpose");
        });
        assert!(catch_unwind(AssertUnwindSafe(|| renderer.wait(number))).is_err());
        assert!(thread.join().is_err());
    }
}

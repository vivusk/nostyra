//! Programs may look at what was drawn. Then the graphics card has to say what is in the
//! chip's memory. Where it cannot be waited for, as in a page, it is asked, and until the
//! answer is there the program sees what it saw last.

use std::future::{poll_fn, Future};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Poll, Waker};

use super::gpu::Gpu;
use super::memory::{Pages, BLOCKS, PAGES};
use super::scene::{Upload, Work};
use super::Gs;

const PAGE_BYTES: usize = 8192;
/// Blocks of a page, and the words of a block.
const PAGE_BLOCKS: u32 = 32;
const BLOCK_WORDS: usize = 64;

/// The bytes of a set of pages: beginning and length, neighbours joined.
pub(super) fn ranges(pages: &Pages) -> Vec<(u64, u64)> {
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

/// Pages that the graphics card was asked for.
pub(super) struct Asked {
    pages: Pages,
    buffer: wgpu::Buffer,
    done: Done,
}

/// Whether an answer is there, or false if that failed; and who waits for it.
type Done = Arc<Mutex<(Option<bool>, Option<Waker>)>>;

fn look(done: &Done) -> std::sync::MutexGuard<'_, (Option<bool>, Option<Waker>)> {
    done.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Gpu {
    /// Has ranges of a buffer copied, one behind the other, to where they can be read.
    fn copy_out(&self, from: &wgpu::Buffer, ranges: &[(u64, u64)]) -> wgpu::Buffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fetched"),
            size: ranges.iter().map(|(_, size)| size).sum(),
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
        buffer
    }

    /// The same, and waits for it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn fetch(&self, from: &wgpu::Buffer, ranges: &[(u64, u64)]) -> Option<Vec<u8>> {
        let buffer = self.copy_out(from, ranges);
        buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        self.wait();
        let data = buffer.get_mapped_range(..).ok()?;
        Some(data.to_vec())
    }

    pub(super) fn ask_for(&mut self, pages: &Pages) {
        let buffer = self.copy_out(&self.buffers.memory, &ranges(pages));
        let done = Done::default();
        let tell = done.clone();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let mut tell = look(&tell);
            tell.0 = Some(result.is_ok());
            if let Some(waker) = tell.1.take() {
                waker.wake();
            }
        });
        self.asked.push_back(Asked {
            pages: *pages,
            buffer,
            done,
        });
    }

    /// Everything that was asked for so far has an answer.
    #[cfg_attr(not(target_arch = "wasm32"), expect(dead_code))]
    pub(crate) fn answers_come(&self) -> impl Future<Output = ()> + use<> {
        let all: Vec<Done> = self.asked.iter().map(|asked| asked.done.clone()).collect();
        poll_fn(move |context| {
            for done in &all {
                let mut done = look(done);
                if done.0.is_none() {
                    done.1 = Some(context.waker().clone());
                    return Poll::Pending;
                }
            }
            Poll::Ready(())
        })
    }

    /// The oldest answer, if it is there.
    pub(super) fn next_answer(&mut self) -> Option<(Pages, Option<Vec<u8>>)> {
        self.asked.front()?;
        // In a page the browser does this by itself.
        let _ = self.device.poll(wgpu::PollType::Poll);
        let asked = self.asked.front()?;
        let arrived = look(&asked.done).0?;
        let asked = self.asked.pop_front()?;
        let data = arrived.then(|| asked.buffer.get_mapped_range(..).ok().map(|d| d.to_vec()));
        Some((asked.pages, data.flatten()))
    }
}

impl Gs {
    /// Brings `memory` up to date in these pages, or as close to that as can be.
    pub fn refresh(&mut self, pages: &Pages) {
        self.take_answers();
        let mut old = Pages::default();
        for page in 0..PAGES as u32 {
            let word = self.stale[page as usize / 2] >> (page % 2 * 32);
            if pages.has(page) && word & 0xFFFF_FFFF != 0 {
                old.add(page);
            }
        }
        if old.is_empty() {
            return;
        }
        self.flush();
        let Some(chip) = &mut self.chip else {
            return;
        };
        if let Some(bytes) = chip.read(&old) {
            self.asked.remove(&old);
            self.arrived(&old, &bytes, &old);
            return;
        }
        let mut new = old;
        new.remove(&self.asked);
        if !new.is_empty() {
            chip.ask(&new);
            self.asked.join(&new);
        }
    }

    /// Brings everything here that only the graphics card has. False if it has yet to
    /// answer.
    pub fn gather(&mut self) -> bool {
        self.finish_transfer();
        self.flush();
        let mut all = Pages::default();
        (0..PAGES as u32).for_each(|page| all.add(page));
        self.refresh(&all);
        self.chip.is_none() || self.stale.iter().all(|blocks| *blocks == 0)
    }

    /// Gives the graphics card everything that is here, and nothing else counts.
    pub fn restore_picture_memory(&mut self) {
        let Some(chip) = &mut self.chip else {
            return;
        };
        chip.forget();
        self.scene.work.push(Work::Upload(Upload {
            blocks: (0..BLOCKS).collect(),
            words: self.memory.clone(),
            parts: Vec::new(),
        }));
        self.flush();
    }

    /// Takes what the graphics card was asked for and has answered since.
    pub(super) fn take_answers(&mut self) {
        while let Some((pages, data)) = self.chip.as_mut().and_then(|chip| chip.answer()) {
            let current = self.asked;
            self.asked.remove(&pages);
            if let Some(data) = data {
                self.arrived(&pages, &data, &current);
            }
        }
    }

    /// Puts pages where programs see them, but for blocks that they have filled themselves
    /// since. Those in `current` were not drawn to again.
    fn arrived(&mut self, pages: &Pages, data: &[u8], current: &Pages) {
        let list = (0..PAGES as u32).filter(|page| pages.has(*page));
        for (page, bytes) in list.zip(data.as_chunks::<PAGE_BYTES>().0) {
            let blocks = bytes.as_chunks::<{ BLOCK_WORDS * 4 }>().0;
            for (block, bytes) in (page * PAGE_BLOCKS..).zip(blocks) {
                if !self.is_stale(block) {
                    continue;
                }
                let words = &mut self.memory[block as usize * BLOCK_WORDS..][..BLOCK_WORDS];
                for (word, bytes) in words.iter_mut().zip(bytes.as_chunks::<4>().0) {
                    *word = u32::from_le_bytes(*bytes);
                }
                if current.has(page) {
                    self.made_fresh(block);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::scene::Scene;
    use super::super::Chip;
    use super::*;

    /// A graphics card that takes its time; every word it has is `value`.
    struct Slow {
        value: Arc<Mutex<(u32, bool)>>,
        asked: Vec<Pages>,
    }

    impl Chip for Slow {
        fn draw(&mut self, _: Scene) {}
        fn read(&mut self, _: &Pages) -> Option<Vec<u8>> {
            None
        }
        fn ask(&mut self, pages: &Pages) {
            self.asked.push(*pages);
        }
        fn forget(&mut self) {
            self.asked.clear();
        }
        fn answer(&mut self) -> Option<(Pages, Option<Vec<u8>>)> {
            let (value, ready) = *self.value.lock().unwrap();
            if !ready || self.asked.is_empty() {
                return None;
            }
            let pages = self.asked.remove(0);
            let count = (0..PAGES as u32).filter(|page| pages.has(*page)).count();
            Some((
                pages,
                Some(value.to_le_bytes().repeat(count * PAGE_BYTES / 4)),
            ))
        }
    }

    #[test]
    fn an_answer_comes_later_and_spares_what_was_written_since() {
        let state = Arc::new(Mutex::new((7, false)));
        let mut gs = Gs::new();
        gs.chip = Some(Box::new(Slow {
            value: state.clone(),
            asked: Vec::new(),
        }));
        let mut page = Pages::default();
        page.add(3);
        gs.stale[1] = 0xFFFF_FFFF << 32;
        gs.refresh(&page);
        assert_eq!(gs.memory[3 * 2048], 0);
        // A program fills the first block before the answer comes.
        gs.memory[3 * 2048] = 1;
        gs.made_fresh(3 * 32);
        state.lock().unwrap().1 = true;
        gs.refresh(&page);
        assert_eq!(gs.memory[3 * 2048], 1);
        assert_eq!(gs.memory[3 * 2048 + 64], 7);
        assert_eq!(gs.stale[1], 0);
    }

    #[test]
    fn a_page_that_was_drawn_to_again_stays_out_of_date() {
        let state = Arc::new(Mutex::new((7, false)));
        let mut gs = Gs::new();
        gs.chip = Some(Box::new(Slow {
            value: state.clone(),
            asked: Vec::new(),
        }));
        let mut page = Pages::default();
        page.add(3);
        gs.stale[1] = 0xFFFF_FFFF << 32;
        gs.refresh(&page);
        gs.asked.remove(&page);
        state.lock().unwrap().1 = true;
        gs.take_answers();
        assert_eq!(gs.memory[3 * 2048], 7);
        assert_ne!(gs.stale[1], 0);
    }
}

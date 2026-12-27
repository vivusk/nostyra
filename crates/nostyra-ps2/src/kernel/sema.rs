//! Semaphores.

use super::threads::Wait;
use super::Kernel;
use crate::console::Console;
use std::collections::VecDeque;

#[derive(Clone, Default)]
pub struct Sema {
    count: i32,
    most: i32,
    first: i32,
    attr: u32,
    option: u32,
    waiting: VecDeque<usize>,
}

kept!(Sema {
    count,
    most,
    first,
    attr,
    option,
    waiting
});

impl Sema {
    pub fn is_possible(&self, threads: usize) -> bool {
        self.waiting.iter().all(|id| *id < threads)
    }
}

const FAILED: u32 = u32::MAX;

impl Kernel {
    fn sema(&mut self, id: u32) -> Option<&mut Sema> {
        self.semas.get_mut(id as usize)?.as_mut()
    }

    pub(super) fn leave_sema(&mut self, sema: usize, thread: usize) {
        if let Some(sema) = self.sema(sema as u32) {
            sema.waiting.retain(|other| *other != thread);
        }
    }
}

impl Console {
    pub(super) fn create_sema(&mut self, at: u32) -> u32 {
        let mut word = |i: u32| self.read32(at.wrapping_add(i * 4));
        let first = word(2) as i32;
        let sema = Sema {
            count: first,
            most: word(1) as i32,
            first,
            attr: word(4),
            option: word(5),
            waiting: VecDeque::new(),
        };
        if first < 0 {
            return FAILED;
        }
        let semas = &mut self.kernel.semas;
        let free = (1..semas.len()).find(|id| semas[*id].is_none());
        let id = free.unwrap_or_else(|| {
            semas.push(None);
            semas.len() - 1
        });
        if id > 255 {
            return FAILED;
        }
        semas[id] = Some(sema);
        id as u32
    }

    pub(super) fn delete_sema(&mut self, id: u32) -> u32 {
        let Some(sema) = self.kernel.sema(id) else {
            return FAILED;
        };
        let waiting = std::mem::take(&mut sema.waiting);
        self.kernel.semas[id as usize] = None;
        for thread in waiting {
            self.kernel.release(thread, FAILED);
        }
        self.answer(id);
        self.reschedule();
        id
    }

    pub(super) fn signal_sema(&mut self, id: u32) -> u32 {
        let Some(sema) = self.kernel.sema(id) else {
            return FAILED;
        };
        if let Some(thread) = sema.waiting.pop_front() {
            self.kernel.release(thread, id);
            self.answer(id);
            self.reschedule();
        } else {
            sema.count += 1;
        }
        id
    }

    pub(super) fn wait_sema(&mut self, id: u32) -> Option<u32> {
        let running = self.kernel.running;
        let Some(sema) = self.kernel.sema(id) else {
            return Some(FAILED);
        };
        if sema.count > 0 {
            sema.count -= 1;
            return Some(id);
        }
        sema.waiting.extend(running);
        self.block(Wait::Sema(id as usize));
        None
    }

    pub(super) fn poll_sema(&mut self, id: u32) -> u32 {
        match self.kernel.sema(id) {
            Some(sema) if sema.count > 0 => {
                sema.count -= 1;
                id
            }
            _ => FAILED,
        }
    }

    pub(super) fn refer_sema(&mut self, id: u32, at: u32) -> u32 {
        let Some(sema) = self.kernel.sema(id) else {
            return FAILED;
        };
        let words = [
            sema.count as u32,
            sema.most as u32,
            sema.first as u32,
            sema.waiting.len() as u32,
            sema.attr,
            sema.option,
        ];
        for (i, word) in words.into_iter().enumerate() {
            self.write32(at + i as u32 * 4, word);
        }
        id
    }
}

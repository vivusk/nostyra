//! Pools of memory: of parts with one size or with any, and heaps that grow.

use super::threads::Wait;
use super::{enter, entry, error, Side};

/// A pool hands out parts of one block; `part` is their size, or zero if any size goes.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Pool {
    attributes: u32,
    option: u32,
    at: u32,
    size: u32,
    part: u32,
    /// Places and sizes that are given away, in order.
    used: Vec<(u32, u32)>,
}

kept!(Pool {
    attributes,
    option,
    at,
    size,
    part,
    used
});

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Heap {
    pub number: u32,
    step: u32,
    grows: bool,
    pools: Vec<Pool>,
}

kept!(Heap {
    number,
    step,
    grows,
    pools
});

impl Pool {
    fn take(&mut self, size: u32) -> Option<u32> {
        let size = if self.part > 0 {
            self.part
        } else {
            size.max(1).checked_next_multiple_of(8)?
        };
        let mut from = self.at;
        let mut place = self.used.len();
        for (i, &(at, taken)) in self.used.iter().enumerate() {
            if at - from >= size {
                place = i;
                break;
            }
            from = at + taken;
        }
        if place == self.used.len() && self.at + self.size - from < size {
            return None;
        }
        self.used.insert(place, (from, size));
        Some(from)
    }

    fn give_back(&mut self, at: u32) -> bool {
        let before = self.used.len();
        self.used.retain(|(place, _)| *place != at);
        self.used.len() != before
    }

    fn free(&self) -> u32 {
        self.size - self.used.iter().map(|(_, size)| *size).sum::<u32>()
    }
}

impl Side {
    /// Attributes, an option, then the size of a part and their number, or the size of all.
    pub(crate) fn create_pool(&mut self, at: u32, parts: bool) -> u32 {
        let about: [u32; 4] = std::array::from_fn(|i| self.read32(at.wrapping_add(i as u32 * 4)));
        let [attributes, option, first, second] = about;
        let part = if parts {
            first.clamp(1, 1 << 21).next_multiple_of(4)
        } else {
            0
        };
        let size = if parts {
            part.saturating_mul(second)
        } else {
            first.min(1 << 22).next_multiple_of(8)
        };
        let from = u32::from(attributes & 0x200 != 0);
        let at = self.allocate(from, size, 0);
        if at == 0 {
            return error::NO_MEMORY;
        }
        let pool = Pool {
            attributes,
            option,
            at,
            size,
            part,
            used: Vec::new(),
        };
        enter(&mut self.system.pools, pool)
    }

    pub(crate) fn delete_pool(&mut self, number: u32) -> u32 {
        let Some(pool) = entry(&mut self.system.pools, number) else {
            return error::NO_FPL;
        };
        let at = pool.at;
        self.system.pools[number as usize] = None;
        self.free(at);
        for thread in self.waiting(|wait| matches!(wait, Wait::Pool(id, _) if *id == number)) {
            self.go_on(thread, error::DELETED);
        }
        0
    }

    pub(crate) fn take_from_pool(&mut self, number: u32, size: u32, may_wait: bool) -> Option<u32> {
        let Some(pool) = entry(&mut self.system.pools, number) else {
            return Some(error::NO_FPL);
        };
        match pool.take(size) {
            Some(at) => Some(at),
            None if may_wait => {
                self.wait_for(Wait::Pool(number, size));
                None
            }
            None => Some(error::NO_MEMORY),
        }
    }

    pub(crate) fn give_to_pool(&mut self, number: u32, at: u32) -> u32 {
        let Some(pool) = entry(&mut self.system.pools, number) else {
            return error::NO_FPL;
        };
        if !pool.give_back(at) {
            return error::BAD_BLOCK;
        }
        let by_priority = pool.attributes & 1 != 0;
        let mine = |wait: &Wait| matches!(wait, Wait::Pool(id, _) if *id == number);
        while let Some(thread) = self.next_waiting(by_priority, mine) {
            let wait = self.system.threads[thread].as_ref().map(|t| t.wait);
            let Some(Wait::Pool(_, size)) = wait else {
                break;
            };
            let taken = entry(&mut self.system.pools, number).and_then(|pool| pool.take(size));
            let Some(at) = taken else {
                break;
            };
            self.go_on(thread, at);
        }
        0
    }

    pub(crate) fn refer_pool(&mut self, number: u32, at: u32) -> u32 {
        let mine = |wait: &Wait| matches!(wait, Wait::Pool(id, _) if *id == number);
        let waiting = self.waiting(mine).len() as u32;
        let Some(pool) = entry(&mut self.system.pools, number) else {
            return error::NO_FPL;
        };
        let mut words = vec![pool.attributes, pool.option];
        if pool.part > 0 {
            words.extend([pool.part, pool.size / pool.part, pool.free() / pool.part]);
        } else {
            words.extend([pool.size, pool.free()]);
        }
        words.push(waiting);
        self.give_all(at, &words);
        0
    }

    // ---- heaps ----

    fn heap_pool(&mut self, size: u32) -> Option<Pool> {
        let at = self.allocate(0, size, 0);
        (at != 0).then(|| Pool {
            attributes: 0,
            option: 0,
            at,
            size: size.next_multiple_of(256),
            part: 0,
            used: Vec::new(),
        })
    }

    /// The number of a heap is where its first block lies.
    pub(crate) fn create_heap(&mut self, step: u32, flags: u32) -> u32 {
        let step = step.clamp(256, 1 << 21);
        let Some(pool) = self.heap_pool(step) else {
            return 0;
        };
        let number = pool.at;
        self.system.heaps.push(Heap {
            number,
            step,
            grows: flags & 1 != 0,
            pools: vec![pool],
        });
        number
    }

    pub(crate) fn delete_heap(&mut self, number: u32) {
        let heaps = &mut self.system.heaps;
        if let Some(place) = heaps.iter().position(|heap| heap.number == number) {
            for pool in heaps.remove(place).pools {
                self.free(pool.at);
            }
        }
    }

    pub(crate) fn take_from_heap(&mut self, number: u32, size: u32) -> u32 {
        let place = self.system.heaps.iter().position(|h| h.number == number);
        let Some(place) = place else {
            return 0;
        };
        let heap = &mut self.system.heaps[place];
        if let Some(at) = heap.pools.iter_mut().find_map(|pool| pool.take(size)) {
            return at;
        }
        if !heap.grows {
            return 0;
        }
        let step = heap.step.max(size.min(1 << 21));
        let Some(mut pool) = self.heap_pool(step) else {
            return 0;
        };
        let at = pool.take(size).unwrap_or(0);
        self.system.heaps[place].pools.push(pool);
        at
    }

    pub(crate) fn give_to_heap(&mut self, number: u32, at: u32) -> u32 {
        let heap = self.system.heaps.iter_mut().find(|h| h.number == number);
        let found = heap.is_some_and(|heap| heap.pools.iter_mut().any(|pool| pool.give_back(at)));
        if found {
            0
        } else {
            u32::MAX
        }
    }

    pub(crate) fn heap_free(&self, number: u32) -> u32 {
        let heap = self.system.heaps.iter().find(|h| h.number == number);
        heap.map_or(0, |heap| heap.pools.iter().map(Pool::free).sum())
    }
}

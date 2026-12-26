//! What threads wait for each other with: semaphores, event flags, mutexes, and pools of
//! memory.

use super::{errors, object, wait};
use crate::console::Console;

/// Waiting threads get it by priority, not by who came first.
const BY_PRIORITY: u32 = 0x100;

impl Console {
    fn attributes(&mut self, kind: u8, uid: u32) -> u32 {
        self.kernel
            .object(kind, uid)
            .map_or(0, |object| object.values[0])
    }

    /// Gives a semaphore's count to those who wait for it.
    pub fn serve_semaphore(&mut self, uid: u32) {
        let by_priority = self.attributes(object::SEMAPHORE, uid) & BY_PRIORITY != 0;
        for number in self.waiting(wait::SEMAPHORE, uid, by_priority) {
            let wanted = self.kernel.threads[number].wait.wanted[0];
            let Some(semaphore) = self.kernel.object(object::SEMAPHORE, uid) else {
                return;
            };
            if semaphore.values[1] < wanted {
                return;
            }
            semaphore.values[1] -= wanted;
            self.wake(number, 0);
        }
    }

    /// Wakes those for whom enough bits are set.
    pub fn serve_event_flag(&mut self, uid: u32) {
        for number in self.waiting(wait::EVENT_FLAG, uid, false) {
            let [bits, how, to] = self.kernel.threads[number].wait.wanted;
            if self.take_bits(uid, bits, how, to) {
                self.wake(number, 0);
            }
        }
    }

    /// Whether an event flag has the bits that somebody wants. If so, they may be cleared.
    fn take_bits(&mut self, uid: u32, bits: u32, how: u32, to: u32) -> bool {
        let Some(flag) = self.kernel.object(object::EVENT_FLAG, uid) else {
            return false;
        };
        let now = flag.values[1];
        let holds = if how & 1 != 0 {
            now & bits != 0
        } else {
            now & bits == bits
        };
        if holds {
            if how & 0x10 != 0 {
                flag.values[1] = 0;
            } else if how & 0x20 != 0 {
                flag.values[1] &= !bits;
            }
            if to != 0 {
                self.write_word(to, now);
            }
        }
        holds
    }

    /// A free block of a pool with blocks of one size. Which ones are free is written behind
    /// them.
    fn take_block(&mut self, uid: u32) -> Option<u32> {
        let [_, start, size, count, ..] = self.kernel.object(object::FIXED_POOL, uid)?.values;
        let marks = start + size * count;
        let free = (0..count).find(|i| self.read_byte(marks + i) == 0)?;
        self.write_bytes(marks + free, &[1]);
        Some(start + size * free)
    }
}

// Semaphores: attributes, count, first count, most.

pub fn create_semaphore(c: &mut Console) -> u32 {
    let name = c.name(c.a(0));
    let values = [c.a(1), c.a(2), c.a(2), c.a(3), 0, 0];
    let uid = c.kernel.add(object::SEMAPHORE, name, values);
    uid.unwrap_or(errors::NO_MEMORY)
}

pub fn delete_semaphore(c: &mut Console) -> u32 {
    let uid = c.a(0);
    if c.kernel.remove(object::SEMAPHORE, uid).is_none() {
        return errors::UNKNOWN_SEMAPHORE;
    }
    c.wake_all(wait::SEMAPHORE, uid, errors::WAIT_DELETED);
    0
}

pub fn signal_semaphore(c: &mut Console) -> u32 {
    let (uid, more) = (c.a(0), c.a(1));
    let waiting = c.waiting(wait::SEMAPHORE, uid, false).len() as u32;
    let Some(semaphore) = c.kernel.object(object::SEMAPHORE, uid) else {
        return errors::UNKNOWN_SEMAPHORE;
    };
    let sum = semaphore.values[1].saturating_add(more);
    if sum.saturating_sub(waiting) > semaphore.values[3] {
        return errors::SEMAPHORE_OVERFLOW;
    }
    semaphore.values[1] = sum;
    c.serve_semaphore(uid);
    0
}

pub fn wait_semaphore(c: &mut Console) -> u32 {
    let (uid, wanted, timeout) = (c.a(0), c.a(1), c.a(2));
    let has_waiting = !c.waiting(wait::SEMAPHORE, uid, false).is_empty();
    let Some(semaphore) = c.kernel.object(object::SEMAPHORE, uid) else {
        return errors::UNKNOWN_SEMAPHORE;
    };
    if wanted == 0 || wanted > semaphore.values[3] {
        return errors::ILLEGAL_COUNT;
    }
    if semaphore.values[1] >= wanted && !has_waiting {
        semaphore.values[1] -= wanted;
        return 0;
    }
    c.sleep_for(wait::SEMAPHORE, uid, [wanted, 0, 0], timeout)
}

pub fn poll_semaphore(c: &mut Console) -> u32 {
    let (uid, wanted) = (c.a(0), c.a(1));
    let Some(semaphore) = c.kernel.object(object::SEMAPHORE, uid) else {
        return errors::UNKNOWN_SEMAPHORE;
    };
    if semaphore.values[1] < wanted {
        return errors::SEMAPHORE_ZERO;
    }
    semaphore.values[1] -= wanted;
    0
}

pub fn cancel_semaphore(c: &mut Console) -> u32 {
    let (uid, count, to) = (c.a(0), c.a(1), c.a(2));
    let waiting = c.waiting(wait::SEMAPHORE, uid, false).len() as u32;
    let Some(semaphore) = c.kernel.object(object::SEMAPHORE, uid) else {
        return errors::UNKNOWN_SEMAPHORE;
    };
    let first = semaphore.values[2];
    semaphore.values[1] = if count as i32 >= 0 { count } else { first };
    if to != 0 {
        c.write_word(to, waiting);
    }
    c.wake_all(wait::SEMAPHORE, uid, errors::WAIT_CANCELLED);
    0
}

pub fn refer_semaphore(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    let waiting = c.waiting(wait::SEMAPHORE, uid, false).len() as u32;
    let Some(semaphore) = c.kernel.object(object::SEMAPHORE, uid).copied() else {
        return errors::UNKNOWN_SEMAPHORE;
    };
    c.write_bytes(to + 4, &semaphore.name);
    let [attributes, count, first, most, ..] = semaphore.values;
    for (i, value) in [attributes, first, count, most, waiting]
        .into_iter()
        .enumerate()
    {
        c.write_word(to + 36 + 4 * i as u32, value);
    }
    0
}

// Event flags: attributes, bits.

pub fn create_event_flag(c: &mut Console) -> u32 {
    let name = c.name(c.a(0));
    let values = [c.a(1), c.a(2), c.a(2), 0, 0, 0];
    let uid = c.kernel.add(object::EVENT_FLAG, name, values);
    uid.unwrap_or(errors::NO_MEMORY)
}

pub fn delete_event_flag(c: &mut Console) -> u32 {
    let uid = c.a(0);
    if c.kernel.remove(object::EVENT_FLAG, uid).is_none() {
        return errors::UNKNOWN_EVENT_FLAG;
    }
    c.wake_all(wait::EVENT_FLAG, uid, errors::WAIT_DELETED);
    0
}

pub fn set_event_flag(c: &mut Console) -> u32 {
    let (uid, bits) = (c.a(0), c.a(1));
    let Some(flag) = c.kernel.object(object::EVENT_FLAG, uid) else {
        return errors::UNKNOWN_EVENT_FLAG;
    };
    flag.values[1] |= bits;
    c.serve_event_flag(uid);
    0
}

pub fn clear_event_flag(c: &mut Console) -> u32 {
    let (uid, bits) = (c.a(0), c.a(1));
    let Some(flag) = c.kernel.object(object::EVENT_FLAG, uid) else {
        return errors::UNKNOWN_EVENT_FLAG;
    };
    flag.values[1] &= bits;
    0
}

pub fn wait_event_flag(c: &mut Console) -> u32 {
    let [uid, bits, how, to, timeout] = [0, 1, 2, 3, 4].map(|i| c.a(i));
    if c.kernel.object(object::EVENT_FLAG, uid).is_none() {
        return errors::UNKNOWN_EVENT_FLAG;
    }
    if c.take_bits(uid, bits, how, to) {
        return 0;
    }
    c.sleep_for(wait::EVENT_FLAG, uid, [bits, how, to], timeout)
}

pub fn poll_event_flag(c: &mut Console) -> u32 {
    let [uid, bits, how, to] = [0, 1, 2, 3].map(|i| c.a(i));
    if c.take_bits(uid, bits, how, to) {
        0
    } else {
        errors::EVENT_FLAG_CONDITION
    }
}

// Pools with blocks of one size: attributes, start, size, count, block.

pub fn create_fixed_pool(c: &mut Console) -> u32 {
    let name = c.name(c.a(0));
    let [attributes, size, count] = [2, 3, 4].map(|i| c.a(i));
    let size = size.max(1).next_multiple_of(4);
    let Some(bytes) = size
        .checked_mul(count)
        .and_then(|all| all.checked_add(count))
    else {
        return errors::NO_MEMORY;
    };
    let Some(start) = c.allocate(bytes, attributes & 0x4000 != 0, 256) else {
        return errors::NO_MEMORY;
    };
    c.fill(start + size * count, count, 0);
    let values = [attributes, start, size, count, 0, 0];
    let uid = c.kernel.add(object::FIXED_POOL, name, values);
    uid.unwrap_or(errors::NO_MEMORY)
}

pub fn delete_fixed_pool(c: &mut Console) -> u32 {
    let uid = c.a(0);
    let Some(pool) = c.kernel.remove(object::FIXED_POOL, uid) else {
        return errors::UNKNOWN_FIXED_POOL;
    };
    c.free(pool.values[1]);
    c.wake_all(wait::FIXED_POOL, uid, errors::WAIT_DELETED);
    0
}

pub fn allocate_fixed(c: &mut Console) -> u32 {
    let (uid, to, timeout) = (c.a(0), c.a(1), c.a(2));
    if c.kernel.object(object::FIXED_POOL, uid).is_none() {
        return errors::UNKNOWN_FIXED_POOL;
    }
    if let Some(block) = c.take_block(uid) {
        c.write_word(to, block);
        return 0;
    }
    c.sleep_for(wait::FIXED_POOL, uid, [to, 0, 0], timeout)
}

pub fn try_allocate_fixed(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    match c.take_block(uid) {
        Some(block) => {
            c.write_word(to, block);
            0
        }
        None => errors::NO_MEMORY,
    }
}

pub fn free_fixed(c: &mut Console) -> u32 {
    let (uid, block) = (c.a(0), c.a(1));
    let Some(pool) = c.kernel.object(object::FIXED_POOL, uid) else {
        return errors::UNKNOWN_FIXED_POOL;
    };
    let [attributes, start, size, count, ..] = pool.values;
    let number = block.wrapping_sub(start) / size.max(1);
    if number >= count {
        return 0x8002_01B6;
    }
    c.write_bytes(start + size * count + number, &[0]);
    let by_priority = attributes & BY_PRIORITY != 0;
    if let Some(&first) = c.waiting(wait::FIXED_POOL, uid, by_priority).first() {
        let to = c.kernel.threads[first].wait.wanted[0];
        if let Some(block) = c.take_block(uid) {
            c.write_word(to, block);
            c.wake(first, 0);
        }
    }
    0
}

// Mutexes: attributes, how often it is locked, by whom.

pub fn create_mutex(c: &mut Console) -> u32 {
    let name = c.name(c.a(0));
    let owner = super::threads::id(c);
    let count = c.a(2);
    let values = [c.a(1), count, if count > 0 { owner } else { 0 }, 0, 0, 0];
    let uid = c.kernel.add(object::MUTEX, name, values);
    uid.unwrap_or(errors::NO_MEMORY)
}

pub fn delete_mutex(c: &mut Console) -> u32 {
    let uid = c.a(0);
    if c.kernel.remove(object::MUTEX, uid).is_none() {
        return errors::UNKNOWN_MUTEX;
    }
    c.wake_all(wait::MUTEX, uid, errors::WAIT_DELETED);
    0
}

fn take_mutex(c: &mut Console, uid: u32, count: u32) -> Option<bool> {
    let thread = super::threads::id(c);
    let mutex = c.kernel.object(object::MUTEX, uid)?;
    let is_mine = mutex.values[1] == 0 || mutex.values[2] == thread;
    if is_mine {
        mutex.values[1] += count;
        mutex.values[2] = thread;
    }
    Some(is_mine)
}

pub fn lock_mutex(c: &mut Console) -> u32 {
    let (uid, count, timeout) = (c.a(0), c.a(1), c.a(2));
    match take_mutex(c, uid, count) {
        None => errors::UNKNOWN_MUTEX,
        Some(true) => 0,
        Some(false) => c.sleep_for(wait::MUTEX, uid, [count, 0, 0], timeout),
    }
}

pub fn try_lock_mutex(c: &mut Console) -> u32 {
    match take_mutex(c, c.a(0), c.a(1)) {
        None => errors::UNKNOWN_MUTEX,
        Some(true) => 0,
        Some(false) => errors::MUTEX_LOCKED,
    }
}

pub fn unlock_mutex(c: &mut Console) -> u32 {
    let (uid, count) = (c.a(0), c.a(1));
    let Some(mutex) = c.kernel.object(object::MUTEX, uid) else {
        return errors::UNKNOWN_MUTEX;
    };
    mutex.values[1] = mutex.values[1].saturating_sub(count);
    if mutex.values[1] > 0 {
        return 0;
    }
    let by_priority = mutex.values[0] & BY_PRIORITY != 0;
    if let Some(&first) = c.waiting(wait::MUTEX, uid, by_priority).first() {
        let thread = &c.kernel.threads[first];
        let (owner, count) = (thread.uid, thread.wait.wanted[0]);
        if let Some(mutex) = c.kernel.object(object::MUTEX, uid) {
            mutex.values[1] = count;
            mutex.values[2] = owner;
        }
        c.wake(first, 0);
    }
    0
}

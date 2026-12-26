//! Pools of blocks that each thread has one of: memory of its own.

use super::threads::result;
use super::{errors, object, wait, Object};
use crate::console::Console;

/// Blocks come from the upper end of memory.
const FROM_ABOVE: u32 = 0x4000;
/// What the attributes may say.
const ATTRIBUTES: u32 = 0x41FF;
const POOLS: usize = 16;

/// The numbers of a pool in its object. Each block in use is an object, too, with the pool, its
/// place in there and the thread.
mod value {
    /// All that threads wait for have their attributes here.
    pub const ATTRIBUTES: usize = 0;
    pub const START: usize = 1;
    pub const SIZE: usize = 2;
    pub const COUNT: usize = 3;
    pub const NUMBER: usize = 4;
    /// From one block to the next.
    pub const STRIDE: usize = 5;
    /// Where the search for a free block begins: behind the one that was taken last.
    pub const NEXT: usize = 6;
}

impl Console {
    fn blocks_of(&self, pool: u32) -> impl Iterator<Item = &Object> {
        let objects = self.kernel.objects().iter();
        objects.filter(move |object| object.kind == object::LOCAL && object.values[0] == pool)
    }

    /// A free block for a thread that has none.
    pub fn take_local(&mut self, pool: u32, thread: u32) -> Option<u32> {
        let values = self.kernel.object(object::LOCALS, pool)?.values;
        let (count, next) = (values[value::COUNT], values[value::NEXT]);
        let used: Vec<u32> = self.blocks_of(pool).map(|block| block.values[1]).collect();
        // One of the first places behind `next` is free, or none is.
        let mut places = (0..count.min(used.len() as u32 + 1)).map(|i| {
            let place = u64::from(next) + u64::from(i);
            (place % u64::from(count)) as u32
        });
        let place = places.find(|place| !used.contains(place))?;
        let is_there = self
            .kernel
            .add(object::LOCAL, [0; 32], [pool, place, thread]);
        if is_there.is_none() {
            return Some(0);
        }
        if let Some(pool) = self.kernel.object(object::LOCALS, pool) {
            pool.values[value::NEXT] = place + 1;
        }
        self.fill(address(&values, place), values[value::SIZE], 0);
        self.spend(values[value::SIZE]);
        Some(address(&values, place))
    }

    /// Blocks of a thread go to those that wait for one. No pool stands for all of them.
    pub fn free_locals(&mut self, pool: u32, thread: u32) {
        for i in 0..self.kernel.objects().len() {
            let object = &mut self.kernel.objects[i];
            let [of, _, owner, ..] = object.values;
            if object.kind == object::LOCAL && owner == thread && (pool == 0 || of == pool) {
                *object = Object::default();
                self.serve(wait::LOCALS, of);
            }
        }
    }
}

fn address(values: &[u32], place: u32) -> u32 {
    values[value::START].wrapping_add(place.wrapping_mul(values[value::STRIDE]))
}

pub fn create(c: &mut Console) -> u32 {
    let [part, attributes, size, count, options] = [1, 2, 3, 4, 5].map(|i| c.a(i));
    result((|| {
        if c.a(0) == 0 {
            return Err(errors::NO_MEMORY);
        }
        if !super::pools::is_part(part) {
            return Err(errors::ILLEGAL_ARGUMENT);
        }
        if ![2, 5, 6].contains(&part) {
            return Err(errors::NOT_CLOSED);
        }
        if attributes & !ATTRIBUTES != 0 {
            return Err(errors::ILLEGAL_ATTRIBUTE);
        }
        if size == 0 || count == 0 {
            return Err(errors::NO_CHUNK_SIZE);
        }
        // The options begin with their size.
        let mut alignment = 4;
        if options != 0 && c.read_word(options) >= 8 {
            alignment = c.read_word(options.wrapping_add(4)).max(1);
            if !alignment.is_power_of_two() {
                return Err(errors::ILLEGAL_ARGUMENT);
            }
        }
        let stride = size.checked_next_multiple_of(alignment.max(4));
        let whole = stride.and_then(|stride| Some((stride, stride.checked_mul(count)?)));
        let (stride, whole) = whole.ok_or(errors::NO_CHUNK_SIZE)?;
        let pools = c.kernel.objects().iter();
        let used: Vec<u32> = pools
            .filter(|object| object.kind == object::LOCALS)
            .map(|object| object.values[value::NUMBER])
            .collect();
        if used.len() >= POOLS {
            return Err(errors::TOO_MANY_LOCALS);
        }
        let number = (0..).find(|number| !used.contains(number)).unwrap_or(0);
        let start = c.allocate(whole, attributes & FROM_ABOVE != 0, 256);
        let start = start.ok_or(errors::NO_MEMORY)?;
        let values = [attributes, start, size, count, number, stride, 0];
        let uid = c.kernel.add(object::LOCALS, c.name(c.a(0)), values);
        uid.ok_or_else(|| {
            c.free(start);
            errors::NO_MEMORY
        })
    })())
}

pub fn delete(c: &mut Console) -> u32 {
    let uid = c.a(0);
    let Some(pool) = c.kernel.object(object::LOCALS, uid).copied() else {
        return errors::UNKNOWN_LOCALS;
    };
    if c.blocks_of(uid).next().is_some() {
        return errors::LOCALS_IN_USE;
    }
    c.kernel.remove(object::LOCALS, uid);
    c.free(pool.values[value::START]);
    0
}

/// The block of the thread that runs. It gets one the first time, and waits if there is none.
pub fn get(c: &mut Console) -> u32 {
    let uid = c.a(0);
    let running = c.thread(0).filter(|_| !c.kernel.in_interrupt);
    let thread = running.map(|i| c.kernel.threads[i].uid);
    let pool = c.kernel.object(object::LOCALS, uid).copied();
    let (Some(thread), Some(pool)) = (thread, pool) else {
        return 0;
    };
    let own = c.blocks_of(uid).find(|block| block.values[2] == thread);
    if let Some(own) = own {
        return address(&pool.values, own.values[1]);
    }
    match c.take_local(uid, thread) {
        Some(address) => address,
        None => c.sleep_for(wait::LOCALS, uid, [0; 4], 0),
    }
}

/// The thread gives its block back.
pub fn free(c: &mut Console) -> u32 {
    let uid = c.a(0);
    if c.kernel.object(object::LOCALS, uid).is_none() {
        return errors::UNKNOWN_LOCALS;
    }
    let thread = c.thread(0).map_or(0, |i| c.kernel.threads[i].uid);
    c.free_locals(uid, thread);
    0
}

pub fn refer(c: &mut Console) -> u32 {
    let uid = c.a(0);
    let Some(pool) = c.kernel.object(object::LOCALS, uid).copied() else {
        return errors::UNKNOWN_LOCALS;
    };
    let [size, count, attributes, number] =
        [value::SIZE, value::COUNT, value::ATTRIBUTES, value::NUMBER].map(|i| pool.values[i]);
    let used = c.blocks_of(uid).count() as u32;
    let numbers = [
        attributes,
        number,
        size,
        count,
        count.saturating_sub(used),
        c.count_waiting(wait::LOCALS, uid),
    ];
    c.refer(c.a(1), &pool.name, &numbers);
    0
}

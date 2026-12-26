//! Pools of blocks that each thread has one of: memory of its own.

use super::threads::result;
use super::{errors, object, Object};
use crate::console::Console;

/// Blocks come from the upper end of memory.
const FROM_ABOVE: u32 = 0x4000;

/// The numbers of a pool in its object. Each block in use is an object, too, with the pool, its
/// place in there and the thread.
mod value {
    pub const START: usize = 0;
    pub const SIZE: usize = 1;
    pub const COUNT: usize = 2;
    pub const ATTRIBUTES: usize = 3;
    pub const NUMBER: usize = 4;
}

impl Console {
    fn blocks_of(&self, pool: u32) -> impl Iterator<Item = &Object> {
        let objects = self.kernel.objects().iter();
        objects.filter(move |object| object.kind == object::LOCAL && object.values[0] == pool)
    }

    /// The block of the thread that runs. It gets one the first time.
    fn local_block(&mut self, pool: u32) -> Option<u32> {
        let thread = self.thread(0).map(|i| self.kernel.threads[i].uid)?;
        let values = self.kernel.object(object::LOCALS, pool)?.values;
        let own = self
            .blocks_of(pool)
            .find(|block| block.values[2] == thread)
            .map(|block| block.values[1]);
        let place = match own {
            Some(place) => place,
            None => {
                let used: Vec<u32> = self.blocks_of(pool).map(|block| block.values[1]).collect();
                let place = (0..values[value::COUNT]).find(|place| !used.contains(place))?;
                self.kernel
                    .add(object::LOCAL, [0; 32], [pool, place, thread])?;
                self.fill(address(&values, place), values[value::SIZE], 0);
                place
            }
        };
        Some(address(&values, place))
    }

    /// Blocks of a thread that has ended, or of a pool that is gone.
    pub fn free_locals(&mut self, is_free: impl Fn([u32; 3]) -> bool) {
        for i in 0..self.kernel.objects().len() {
            let object = &mut self.kernel.objects[i];
            let [pool, place, thread, ..] = object.values;
            if object.kind == object::LOCAL && is_free([pool, place, thread]) {
                *object = Object::default();
            }
        }
    }
}

fn address(values: &[u32], place: u32) -> u32 {
    values[value::START].wrapping_add(place.wrapping_mul(stride(values[value::SIZE])))
}

fn stride(size: u32) -> u32 {
    size.wrapping_add(3) & !3
}

pub fn create(c: &mut Console) -> u32 {
    let [partition, attributes, size, count] = [1, 2, 3, 4].map(|i| c.a(i));
    result((|| {
        if c.a(0) == 0 {
            return Err(errors::NO_MEMORY);
        }
        if partition != 2 {
            return Err(errors::NOT_CLOSED);
        }
        if size == 0 || count == 0 {
            return Err(errors::NO_CHUNK_SIZE);
        }
        let whole = size.checked_next_multiple_of(4);
        let whole = whole.and_then(|size| size.checked_mul(count));
        let start = whole.and_then(|size| c.allocate(size, attributes & FROM_ABOVE != 0, 256));
        let start = start.ok_or(errors::NO_MEMORY)?;
        let used: Vec<u32> = c
            .kernel
            .objects()
            .iter()
            .filter(|object| object.kind == object::LOCALS)
            .map(|object| object.values[value::NUMBER])
            .collect();
        let number = (0..).find(|number| !used.contains(number)).unwrap_or(0);
        let values = [start, size, count, attributes, number];
        let uid = c.kernel.add(object::LOCALS, c.name(c.a(0)), values);
        uid.ok_or(errors::NO_MEMORY)
    })())
}

pub fn delete(c: &mut Console) -> u32 {
    let uid = c.a(0);
    let Some(pool) = c.kernel.remove(object::LOCALS, uid) else {
        return errors::UNKNOWN_LOCALS;
    };
    c.free(pool.values[value::START]);
    c.free_locals(|[pool, ..]| pool == uid);
    0
}

pub fn get(c: &mut Console) -> u32 {
    c.local_block(c.a(0)).unwrap_or(0)
}

/// The thread gives its block back.
pub fn free(c: &mut Console) -> u32 {
    let uid = c.a(0);
    if c.kernel.object(object::LOCALS, uid).is_none() {
        return errors::UNKNOWN_LOCALS;
    }
    let thread = c.thread(0).map_or(0, |i| c.kernel.threads[i].uid);
    c.free_locals(|[pool, _, owner]| pool == uid && owner == thread);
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
        0,
    ];
    c.refer(c.a(1), &pool.name, &numbers);
    0
}

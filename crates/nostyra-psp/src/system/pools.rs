//! Pools of memory with pieces of any size.

use super::{errors, object, wait};
use crate::console::Console;

const FROM_ABOVE: u32 = 0x4000;
const ATTRIBUTES: u32 = 0x43FF;
/// Bytes of a pool that belong to the system, before the pieces and behind them.
const BEFORE: u32 = 0x18;
const BEHIND: u32 = 8;
/// A pool that is not larger than this is made as large as the next number.
const SMALLEST: u32 = 0x30;
const INSTEAD: u32 = 0x1000;
/// Before each piece are two words for the system.
const HEAD: u32 = 8;

/// The parts of memory that programs may name.
pub fn is_part(part: u32) -> bool {
    (1..=6).contains(&part)
}

// Attributes, where the block of memory is, bytes for pieces, how many of them are free, and
// the free piece behind which the search begins.
//
// Free pieces are in a ring, by their addresses. The words before a piece are the address of
// the next one and its size with these words. If it is in use, the first word is the number
// of the pool instead. A program may write there whatever it likes, so nothing that is read
// from there is taken for granted.

/// What the words before a free piece say.
#[derive(Clone, Copy)]
struct Piece {
    next: u32,
    size: u32,
}

/// The pieces of a pool.
#[derive(Clone, Copy)]
struct Pool {
    from: u32,
    to: u32,
}

impl Pool {
    fn new(start: u32, size: u32) -> Self {
        let from = start.wrapping_add(BEFORE);
        Self {
            from,
            to: from.wrapping_add(size),
        }
    }

    /// Whether a piece may be there.
    fn holds(self, at: u32, size: u32) -> bool {
        let is_inside = at >= self.from && at < self.to && size <= self.to - at;
        is_inside && at.is_multiple_of(8) && size.is_multiple_of(8) && size >= HEAD
    }

    fn piece(self, c: &Console, at: u32) -> Option<Piece> {
        if !self.holds(at, HEAD) {
            return None;
        }
        let [next, size] = [at, at + 4].map(|at| c.read_word(at));
        self.holds(at, size).then_some(Piece { next, size })
    }

    fn most_steps(self) -> u32 {
        self.to.wrapping_sub(self.from) / 8
    }
}

impl Console {
    fn write_piece(&mut self, at: u32, piece: Piece) {
        self.write_word(at, piece.next);
        self.write_word(at.wrapping_add(4), piece.size);
    }

    /// The upper end of the first free piece that is large enough. The search goes on where
    /// the last one ended.
    pub fn take_piece(&mut self, uid: u32, size: u32) -> Option<u32> {
        let [_, start, whole, free, behind, ..] = self.kernel.object(object::POOL, uid)?.values;
        let pool = Pool::new(start, whole);
        let size = size.checked_next_multiple_of(8)?.checked_add(HEAD)?;
        if size > free {
            return None;
        }
        let mut before = behind;
        for _ in 0..pool.most_steps() {
            self.spend(HEAD);
            let at = pool.piece(self, before)?.next;
            let piece = pool.piece(self, at)?;
            if piece.size < size {
                before = at;
                if at == behind {
                    return None;
                }
                continue;
            }
            let place = at + piece.size - size;
            if place > at {
                let left = piece.size - size;
                self.write_word(at.wrapping_add(4), left);
            } else {
                self.write_word(before, piece.next);
            }
            let is_last = place == at && at == before;
            self.write_word(place, uid);
            self.write_word(place.wrapping_add(4), size);
            let pool = self.kernel.object(object::POOL, uid)?;
            pool.values[3] = free - size;
            pool.values[4] = if is_last { 0 } else { before };
            return Some(place + HEAD);
        }
        None
    }

    /// Puts a piece back into the ring, and together with its neighbours.
    fn give_piece(&mut self, uid: u32, address: u32) -> Result<(), u32> {
        let pool = self.kernel.object(object::POOL, uid);
        let [_, start, whole, free, behind, ..] = pool.ok_or(errors::UNKNOWN_POOL)?.values;
        let pool = Pool::new(start, whole);
        let at = address.wrapping_sub(HEAD);
        let piece = pool.piece(self, at).filter(|piece| piece.next == uid);
        let given = piece.ok_or(errors::NO_PIECE)?.size;
        let mut new = Piece {
            next: at,
            size: given,
        };
        let (mut before, mut place) = (at, at);
        if behind != 0 {
            let (lower_at, lower) = self.piece_before(pool, behind, at)?;
            new.next = lower.next;
            before = lower_at;
            if at + given == lower.next {
                let upper = pool.piece(self, lower.next).ok_or(errors::NO_PIECE)?;
                new.next = upper.next;
                new.size += upper.size;
                if lower_at == lower.next {
                    // It was the only one.
                    new.next = at;
                    before = at;
                }
            }
            if before != at && before + lower.size == at {
                new.size += lower.size;
                place = before;
                // Nobody can free it a second time.
                self.write_word(at, 0);
            } else if before != at {
                self.write_word(before, at);
            }
        }
        self.write_piece(place, new);
        if let Some(pool) = self.kernel.object(object::POOL, uid) {
            pool.values[3] = free.saturating_add(given).min(whole);
            pool.values[4] = before;
        }
        Ok(())
    }

    /// The free piece before an address, or the last one if there is none.
    fn piece_before(&mut self, pool: Pool, from: u32, at: u32) -> Result<(u32, Piece), u32> {
        let mut before = from;
        for _ in 0..pool.most_steps() {
            self.spend(HEAD);
            let piece = pool.piece(self, before).ok_or(errors::NO_PIECE)?;
            let next = piece.next;
            let is_between = before < at && at < next;
            let is_at_end = next <= before && (at > before || at < next);
            if is_between || is_at_end {
                return Ok((before, piece));
            }
            before = next;
        }
        Err(errors::NO_PIECE)
    }
}

pub fn create(c: &mut Console) -> u32 {
    let [name, part, attributes, size] = [0, 1, 2, 3].map(|i| c.a(i));
    if name == 0 {
        return errors::ERROR;
    }
    if !is_part(part) {
        return errors::ILLEGAL_ARGUMENT;
    }
    if attributes & !ATTRIBUTES != 0 {
        return errors::ILLEGAL_ATTRIBUTE;
    }
    if size == 0 {
        return errors::NO_CHUNK_SIZE;
    }
    let size = if size <= SMALLEST { INSTEAD } else { size };
    let block = size.checked_next_multiple_of(8).and_then(|size| {
        let start = c.allocate(size, attributes & FROM_ABOVE != 0, 256)?;
        Some((start, size - BEFORE - BEHIND))
    });
    let Some((start, whole)) = block else {
        return errors::NO_MEMORY;
    };
    let first = start + BEFORE;
    let piece = Piece {
        next: first,
        size: whole,
    };
    c.write_piece(first, piece);
    let name = c.name(name);
    let values = [attributes, start, whole, whole, first];
    let uid = c.kernel.add(object::POOL, name, values);
    uid.unwrap_or_else(|| {
        c.free(start);
        errors::NO_MEMORY
    })
}

pub fn delete(c: &mut Console) -> u32 {
    let uid = c.a(0);
    let Some(pool) = c.kernel.remove(object::POOL, uid) else {
        return errors::UNKNOWN_POOL;
    };
    c.free(pool.values[1]);
    c.serve(wait::POOL, uid);
    0
}

/// Whether a pool could ever have a piece of this size.
fn check(c: &mut Console, uid: u32, size: u32) -> Result<(), u32> {
    let pool = c.kernel.object(object::POOL, uid);
    let whole = pool.ok_or(errors::UNKNOWN_POOL)?.values[2];
    if size == 0 || size > whole {
        return Err(errors::NO_CHUNK_SIZE);
    }
    Ok(())
}

pub fn allocate(c: &mut Console) -> u32 {
    let [uid, size, to, timeout] = [0, 1, 2, 3].map(|i| c.a(i));
    if let Err(error) = check(c, uid, size) {
        return error;
    }
    // Nobody gets past those who wait.
    if c.count_waiting(wait::POOL, uid) == 0 {
        if let Some(place) = c.take_piece(uid, size) {
            c.write_word(to, place);
            return 0;
        }
    }
    let result = c.sleep_for(wait::POOL, uid, [size, to, 0, 0], timeout);
    // It may be more important than those who wait already.
    c.serve(wait::POOL, uid);
    result
}

pub fn try_allocate(c: &mut Console) -> u32 {
    let [uid, size, to] = [0, 1, 2].map(|i| c.a(i));
    if let Err(error) = check(c, uid, size) {
        return error;
    }
    let Some(place) = c.take_piece(uid, size) else {
        return errors::NO_MEMORY;
    };
    c.write_word(to, place);
    0
}

pub fn free(c: &mut Console) -> u32 {
    let (uid, address) = (c.a(0), c.a(1));
    if let Err(error) = c.give_piece(uid, address) {
        return error;
    }
    c.serve(wait::POOL, uid);
    0
}

pub fn cancel(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    if c.kernel.object(object::POOL, uid).is_none() {
        return errors::UNKNOWN_POOL;
    }
    c.cancel_waits(wait::POOL, uid, to);
    0
}

pub fn refer(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    let Some(pool) = c.kernel.object(object::POOL, uid).copied() else {
        return errors::UNKNOWN_POOL;
    };
    let [attributes, _, whole, free, ..] = pool.values;
    let waiting = c.count_waiting(wait::POOL, uid);
    c.refer(to, &pool.name, &[attributes, whole, free, waiting]);
    0
}

//! Mutexes: one thread at a time has them. There are two kinds. One is in the system, the
//! light one in the memory of the program, where it can see who has it.

use super::{errors, object, wait};
use crate::console::Console;

/// The thread that has it may take it again.
const RECURSIVE: u32 = 0x200;
const ATTRIBUTES: u32 = 0xBFF;
const LIGHT_ATTRIBUTES: u32 = 0x3FF;
const NOBODY: u32 = u32::MAX;

/// The words of a light one. The first is how often it is locked. Then: by whom, its attributes, how many wait
/// for it, and its number.
mod word {
    pub const OWNER: u32 = 4;
    pub const ATTRIBUTES: u32 = 8;
    pub const WAITING: u32 = 12;
    pub const UID: u32 = 16;
    pub const SIZE: u32 = 32;
}

/// What functions say about each of the two kinds.
struct Kind {
    object: u8,
    wait: u8,
    unknown: u32,
    not_mine: u32,
    too_often: u32,
    not_so_often: u32,
    not_again: u32,
}

const PLAIN: Kind = Kind {
    object: object::MUTEX,
    wait: wait::MUTEX,
    unknown: errors::UNKNOWN_MUTEX,
    not_mine: 0x8002_01C5,
    too_often: 0x8002_01C6,
    not_so_often: 0x8002_01C7,
    not_again: 0x8002_01C8,
};

const LIGHT: Kind = Kind {
    object: object::LIGHT,
    wait: wait::LIGHT,
    unknown: 0x8002_01CA,
    not_mine: 0x8002_01CC,
    too_often: 0x8002_01CD,
    not_so_often: 0x8002_01CE,
    not_again: 0x8002_01CF,
};

impl Console {
    // Attributes, how often it is locked, by whom, how often at first; or attributes, where it
    // is, how often at first.

    /// Attributes, how often it is locked, and by whom.
    fn lock_state(&mut self, kind: u8, uid: u32) -> Option<[u32; 3]> {
        let [attributes, second, owner, ..] = self.kernel.object(kind, uid)?.values;
        Some(if kind == object::LIGHT {
            let owner = self.read_word(second.wrapping_add(word::OWNER));
            [attributes, self.read_word(second), owner]
        } else {
            [attributes, second, owner]
        })
    }

    fn set_lock(&mut self, kind: u8, uid: u32, count: u32, owner: u32) {
        let Some(lock) = self.kernel.object(kind, uid) else {
            return;
        };
        if kind == object::LIGHT {
            let at = lock.values[1];
            self.write_word(at, count);
            self.write_word(at.wrapping_add(word::OWNER), owner);
        } else {
            lock.values[1] = count;
            lock.values[2] = owner;
        }
    }

    /// Gives it to a thread if nobody has it.
    pub fn get_lock(&mut self, kind: u8, uid: u32, count: u32, thread: u32) -> bool {
        let is_free = matches!(self.lock_state(kind, uid), Some([_, 0, _]));
        if is_free {
            self.set_lock(kind, uid, count, thread);
        }
        is_free
    }

    /// `false` if another thread has it.
    fn try_lock(&mut self, kind: &Kind, uid: u32, more: u32) -> Result<bool, u32> {
        let thread = super::threads::id(self);
        let state = self.lock_state(kind.object, uid);
        let [attributes, count, owner] = state.ok_or(kind.unknown)?;
        let is_recursive = attributes & RECURSIVE != 0;
        if more as i32 <= 0 || more > 1 && !is_recursive {
            return Err(errors::ILLEGAL_COUNT);
        }
        if count == 0 {
            self.set_lock(kind.object, uid, more, thread);
            return Ok(true);
        }
        if owner != thread {
            return Ok(false);
        }
        if !is_recursive {
            return Err(kind.not_again);
        }
        let sum = count.checked_add(more).filter(|&sum| sum as i32 > 0);
        self.set_lock(kind.object, uid, sum.ok_or(kind.too_often)?, thread);
        Ok(true)
    }

    fn unlock(&mut self, kind: &Kind, uid: u32, less: u32) -> Result<u32, u32> {
        let thread = super::threads::id(self);
        let state = self.lock_state(kind.object, uid);
        let [attributes, count, owner] = state.ok_or(kind.unknown)?;
        if less as i32 <= 0 || less > 1 && attributes & RECURSIVE == 0 {
            return Err(errors::ILLEGAL_COUNT);
        }
        if count == 0 || owner != thread {
            return Err(kind.not_mine);
        }
        let left = count.checked_sub(less).ok_or(kind.not_so_often)?;
        let owner = if left == 0 { 0 } else { thread };
        self.set_lock(kind.object, uid, left, owner);
        self.serve(kind.wait, uid);
        Ok(0)
    }

    /// A thread has ended: others get the mutexes that it still had. Not the light ones, of
    /// which only the program knows.
    pub fn release_locks(&mut self, thread: u32) {
        for i in 0..self.kernel.objects().len() {
            let mutex = &mut self.kernel.objects[i];
            if mutex.kind == object::MUTEX && mutex.values[1] > 0 && mutex.values[2] == thread {
                mutex.values[1] = 0;
                mutex.values[2] = 0;
                let uid = mutex.uid;
                self.serve(wait::MUTEX, uid);
            }
        }
    }

    /// The number of a light one that is at an address.
    fn light_uid(&self, at: u32) -> u32 {
        self.read_word(at.wrapping_add(word::UID))
    }
}

fn lock_or_wait(c: &mut Console, kind: &Kind, uid: u32) -> u32 {
    let (count, timeout) = (c.a(1), c.a(2));
    match c.try_lock(kind, uid, count) {
        Ok(true) => 0,
        Ok(false) => c.sleep_for(kind.wait, uid, [count, 0, 0, 0], timeout),
        Err(error) => error,
    }
}

/// What a new one must not have.
fn check(name: u32, allowed: u32, attributes: u32, count: u32) -> Result<(), u32> {
    if name == 0 {
        Err(errors::ERROR)
    } else if attributes & !allowed != 0 {
        Err(errors::ILLEGAL_ATTRIBUTE)
    } else if (count as i32) < 0 || count > 1 && attributes & RECURSIVE == 0 {
        Err(errors::ILLEGAL_COUNT)
    } else {
        Ok(())
    }
}

pub fn create(c: &mut Console) -> u32 {
    let (name, attributes, count) = (c.a(0), c.a(1), c.a(2));
    if let Err(error) = check(name, ATTRIBUTES, attributes, count) {
        return error;
    }
    let owner = if count > 0 { super::threads::id(c) } else { 0 };
    let name = c.name(name);
    let values = [attributes, count, owner, count];
    let uid = c.kernel.add(object::MUTEX, name, values);
    uid.unwrap_or(errors::NO_MEMORY)
}

pub fn delete(c: &mut Console) -> u32 {
    let uid = c.a(0);
    if c.kernel.remove(object::MUTEX, uid).is_none() {
        return errors::UNKNOWN_MUTEX;
    }
    c.serve(wait::MUTEX, uid);
    0
}

pub fn lock(c: &mut Console) -> u32 {
    lock_or_wait(c, &PLAIN, c.a(0))
}

pub fn try_lock(c: &mut Console) -> u32 {
    match c.try_lock(&PLAIN, c.a(0), c.a(1)) {
        Ok(true) => 0,
        Ok(false) => errors::MUTEX_LOCKED,
        Err(error) => error,
    }
}

pub fn unlock(c: &mut Console) -> u32 {
    super::threads::result(c.unlock(&PLAIN, c.a(0), c.a(1)))
}

pub fn cancel(c: &mut Console) -> u32 {
    let (uid, count, to) = (c.a(0), c.a(1), c.a(2));
    let Some([attributes, ..]) = c.lock_state(object::MUTEX, uid) else {
        return errors::UNKNOWN_MUTEX;
    };
    let count = if count as i32 > 0 { count } else { 0 };
    if count > 1 && attributes & RECURSIVE == 0 {
        return errors::ILLEGAL_COUNT;
    }
    let owner = if count > 0 { super::threads::id(c) } else { 0 };
    c.set_lock(object::MUTEX, uid, count, owner);
    c.cancel_waits(wait::MUTEX, uid, to);
    0
}

pub fn refer(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    let Some(mutex) = c.kernel.object(object::MUTEX, uid).copied() else {
        return errors::UNKNOWN_MUTEX;
    };
    let [attributes, count, owner, first, ..] = mutex.values;
    let owner = if count == 0 { NOBODY } else { owner };
    let waiting = c.count_waiting(wait::MUTEX, uid);
    let values = [attributes, first, count, owner, waiting];
    c.refer(to, &mutex.name, &values);
    0
}

pub fn create_light(c: &mut Console) -> u32 {
    let [at, name, attributes, count] = [0, 1, 2, 3].map(|i| c.a(i));
    if let Err(error) = check(name, LIGHT_ATTRIBUTES, attributes, count) {
        return error;
    }
    let name = c.name(name);
    let Some(uid) = c.kernel.add(object::LIGHT, name, [attributes, at, count]) else {
        return errors::NO_MEMORY;
    };
    let owner = if count > 0 { super::threads::id(c) } else { 0 };
    c.fill(at, word::SIZE, 0);
    c.write_word(at.wrapping_add(word::ATTRIBUTES), attributes);
    c.write_word(at.wrapping_add(word::UID), uid);
    c.set_lock(object::LIGHT, uid, count, owner);
    0
}

pub fn delete_light(c: &mut Console) -> u32 {
    let at = c.a(0);
    let uid = c.light_uid(at);
    if c.kernel.remove(object::LIGHT, uid).is_none() {
        return LIGHT.unknown;
    }
    c.write_word(at, 0);
    c.write_word(at.wrapping_add(word::OWNER), NOBODY);
    c.write_word(at.wrapping_add(word::WAITING), 0);
    c.write_word(at.wrapping_add(word::UID), NOBODY);
    c.serve(wait::LIGHT, uid);
    0
}

pub fn lock_light(c: &mut Console) -> u32 {
    let uid = c.light_uid(c.a(0));
    lock_or_wait(c, &LIGHT, uid)
}

/// This one says the same whatever the reason is.
pub fn try_lock_light(c: &mut Console) -> u32 {
    let uid = c.light_uid(c.a(0));
    match c.try_lock(&LIGHT, uid, c.a(1)) {
        Ok(true) => 0,
        Err(error) if error == LIGHT.unknown => error,
        _ => errors::MUTEX_LOCKED,
    }
}

pub fn unlock_light(c: &mut Console) -> u32 {
    let uid = c.light_uid(c.a(0));
    super::threads::result(c.unlock(&LIGHT, uid, c.a(1)))
}

fn refer_light_with(c: &mut Console, uid: u32) -> u32 {
    let to = c.a(1);
    let Some(light) = c.kernel.object(object::LIGHT, uid).copied() else {
        return LIGHT.unknown;
    };
    let [attributes, at, first, ..] = light.values;
    let [count, owner] = [at, at.wrapping_add(word::OWNER)].map(|at| c.read_word(at));
    let owner = if count == 0 { NOBODY } else { owner };
    let waiting = c.count_waiting(wait::LIGHT, uid);
    let values = [attributes, uid, at, first, count, owner, waiting];
    c.refer(to, &light.name, &values);
    0
}

pub fn refer_light(c: &mut Console) -> u32 {
    let uid = c.light_uid(c.a(0));
    refer_light_with(c, uid)
}

pub fn refer_light_by_uid(c: &mut Console) -> u32 {
    refer_light_with(c, c.a(0))
}

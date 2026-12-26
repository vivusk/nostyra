//! Message pipes: bytes go from thread to thread, through a buffer that the pipe has. If it
//! has none, or somebody waits already, they go there directly.

use super::sync::BY_PRIORITY;
use super::{errors, object, wait};
use crate::console::Console;
use crate::memory::RAM;

/// Threads that wait for bytes get them by priority.
const RECEIVE_BY_PRIORITY: u32 = 0x1000;
const FROM_ABOVE: u32 = 0x4000;
const ATTRIBUTES: u32 = 0x51FF;

/// How a thread waits: until everything is there, or until anything is. For the second, this
/// is set in the number of bytes that it still wants.
const ANYTHING: u32 = 1 << 31;

// Attributes, where the buffer is, its size, how much of it is full, and where that begins.
// A thread that waits has written what is left: from where or to where, how many bytes and
// how, how many it has moved, and where that number goes.

/// What a program asks for.
struct Order {
    uid: u32,
    address: u32,
    size: u32,
    takes_anything: bool,
    result: u32,
}

impl Order {
    fn new(c: &Console) -> Result<Self, u32> {
        let [uid, address, size, how, result] = [0, 1, 2, 3, 4].map(|i| c.a(i));
        if size > 0 && c.room(address, size) < size {
            return Err(errors::ILLEGAL_RANGE);
        }
        if how > 1 {
            return Err(errors::ILLEGAL_MODE);
        }
        Ok(Self {
            uid,
            address,
            size,
            takes_anything: how == 1,
            result,
        })
    }

    fn wanted(&self) -> [u32; 4] {
        let how = if self.takes_anything { ANYTHING } else { 0 };
        [self.address, self.size | how, 0, self.result]
    }
}

impl Console {
    fn pipe(&mut self, uid: u32) -> Result<[u32; 5], u32> {
        let pipe = self.kernel.object(object::PIPE, uid);
        let [attributes, start, size, used, at, ..] = pipe.ok_or(errors::UNKNOWN_PIPE)?.values;
        // They may come from a damaged state.
        let size = self.room(start, size);
        Ok([attributes, start, size, used.min(size), at % size.max(1)])
    }

    /// Threads that send, or that receive.
    fn at_pipe(&self, kind: u8, uid: u32, attributes: u32) -> Vec<usize> {
        let bit = if kind == wait::PIPE_FULL {
            BY_PRIORITY
        } else {
            RECEIVE_BY_PRIORITY
        };
        self.waiting(kind, uid, attributes & bit != 0)
    }

    /// Bytes that these threads want to send or receive.
    fn sum_at_pipe(&self, threads: &[usize]) -> u32 {
        let left = threads
            .iter()
            .map(|&number| self.kernel.threads[number].wait.wanted[1] & !ANYTHING);
        left.fold(0, u32::saturating_add)
    }

    /// Bytes into the buffer. There is room for them.
    fn fill_pipe(&mut self, uid: u32, bytes: &[u8]) {
        let Ok([_, start, size, used, at]) = self.pipe(uid) else {
            return;
        };
        let to = (u64::from(at) + u64::from(used)) % u64::from(size.max(1));
        let to = to as u32;
        let (first, second) = bytes.split_at(bytes.len().min((size - to) as usize));
        self.write_bytes(start.wrapping_add(to), first);
        self.write_bytes(start, second);
        if let Some(pipe) = self.kernel.object(object::PIPE, uid) {
            pipe.values[3] = used.saturating_add(bytes.len() as u32);
        }
    }

    /// Bytes from the buffer, at most as many as are in it.
    fn drain_pipe(&mut self, uid: u32, most: u32) -> Vec<u8> {
        let Ok([_, start, size, used, at]) = self.pipe(uid) else {
            return Vec::new();
        };
        let count = most.min(used);
        let first = count.min(size - at);
        let mut bytes = self.read_bytes(start.wrapping_add(at), first as usize);
        bytes.extend(self.read_bytes(start, (count - first) as usize));
        if let Some(pipe) = self.kernel.object(object::PIPE, uid) {
            pipe.values[3] = used - count;
            pipe.values[4] = at.wrapping_add(count) % size.max(1);
        }
        bytes
    }

    /// A thread that waits has moved so many bytes. It goes on if that is enough.
    fn has_moved(&mut self, number: usize, count: u32) {
        self.spend(count);
        let [address, left, done, result] = &mut self.kernel.threads[number].wait.wanted;
        *address = address.wrapping_add(count);
        *left -= count;
        *done = done.wrapping_add(count);
        let is_done = *left & !ANYTHING == 0 || *left & ANYTHING != 0 && count > 0;
        let (result, done) = (*result, *done);
        if is_done {
            self.write_result(result, done);
            self.wake(number, 0);
        }
    }

    fn write_result(&mut self, to: u32, count: u32) {
        if to != 0 {
            self.write_word(to, count);
        }
    }

    /// Gives bytes to threads that wait for them. The number of those that somebody took.
    fn give_to_threads(&mut self, uid: u32, attributes: u32, bytes: &[u8]) -> usize {
        let mut given = 0;
        for number in self.at_pipe(wait::PIPE_EMPTY, uid, attributes) {
            let [address, left, ..] = self.kernel.threads[number].wait.wanted;
            let count = (bytes.len() - given).min((left & !ANYTHING) as usize);
            if count == 0 {
                break;
            }
            self.write_bytes(address, &bytes[given..given + count]);
            given += count;
            self.has_moved(number, count as u32);
        }
        given
    }

    /// Takes bytes from threads that wait to send them, at most so many.
    fn take_from_threads(&mut self, uid: u32, attributes: u32, most: u32) -> Vec<u8> {
        let most = most.min(RAM as u32);
        let mut bytes = Vec::new();
        for number in self.at_pipe(wait::PIPE_FULL, uid, attributes) {
            let [address, left, ..] = self.kernel.threads[number].wait.wanted;
            let count = (most - bytes.len() as u32).min(left & !ANYTHING);
            // In a damaged state they may want to send what is not there.
            let count = self.room(address, count);
            if count == 0 {
                break;
            }
            bytes.extend(self.read_bytes(address, count as usize));
            self.has_moved(number, count);
        }
        bytes
    }

    /// Moves what can move between threads that wait and the buffer.
    pub fn move_through_pipe(&mut self, uid: u32) {
        let Ok([attributes, ..]) = self.pipe(uid) else {
            self.wake_all(wait::PIPE_FULL, uid, errors::WAIT_DELETED);
            self.wake_all(wait::PIPE_EMPTY, uid, errors::WAIT_DELETED);
            return;
        };
        // Each turn either ends the wait of a thread, or empties the buffer or fills it.
        for _ in 0..4 * super::THREADS {
            let receivers = self.at_pipe(wait::PIPE_EMPTY, uid, attributes);
            let wanted = self.sum_at_pipe(&receivers);
            let Ok([_, _, size, used, _]) = self.pipe(uid) else {
                return;
            };
            if used > 0 && wanted > 0 {
                let bytes = self.drain_pipe(uid, wanted);
                self.give_to_threads(uid, attributes, &bytes);
            } else {
                let room = (size - used).max(wanted);
                let bytes = self.take_from_threads(uid, attributes, room);
                if bytes.is_empty() {
                    return;
                }
                let given = self.give_to_threads(uid, attributes, &bytes);
                self.fill_pipe(uid, &bytes[given..]);
            }
        }
    }

    /// Whether the bytes are sent. If not, nothing has happened.
    fn send_now(&mut self, order: &Order) -> Result<bool, u32> {
        let &Order { uid, size, .. } = order;
        let [attributes, _, whole, used, _] = self.pipe(uid)?;
        if whole > 0 && size > whole {
            return Err(errors::ILLEGAL_LENGTH);
        }
        // Nobody gets past those who wait.
        let is_first = self.at_pipe(wait::PIPE_FULL, uid, attributes).is_empty();
        let receivers = self.at_pipe(wait::PIPE_EMPTY, uid, attributes);
        let room = (whole - used).saturating_add(self.sum_at_pipe(&receivers));
        let room = if is_first { room } else { 0 };
        let count = size.min(room);
        if count < size && !(order.takes_anything && count > 0) {
            return Ok(false);
        }
        let bytes = self.read_bytes(order.address, count as usize);
        self.spend(count);
        let given = self.give_to_threads(uid, attributes, &bytes);
        self.fill_pipe(uid, &bytes[given..]);
        self.write_result(order.result, count);
        Ok(true)
    }

    /// Whether the bytes have come. If not, nothing has happened.
    fn receive_now(&mut self, order: &Order) -> Result<bool, u32> {
        let &Order { uid, size, .. } = order;
        let [attributes, _, whole, used, _] = self.pipe(uid)?;
        if whole > 0 && size > whole {
            return Err(errors::ILLEGAL_LENGTH);
        }
        let is_first = self.at_pipe(wait::PIPE_EMPTY, uid, attributes).is_empty();
        let senders = self.at_pipe(wait::PIPE_FULL, uid, attributes);
        let there = used.saturating_add(self.sum_at_pipe(&senders));
        let there = if is_first { there } else { 0 };
        let count = size.min(there);
        if count < size && !(order.takes_anything && count > 0) {
            return Ok(false);
        }
        let mut bytes = self.drain_pipe(uid, count);
        let left = count - bytes.len() as u32;
        bytes.extend(self.take_from_threads(uid, attributes, left));
        self.spend(count);
        self.write_bytes(order.address, &bytes);
        self.write_result(order.result, count);
        self.move_through_pipe(uid);
        Ok(true)
    }
}

pub fn create(c: &mut Console) -> u32 {
    let [name, part, attributes, size] = [0, 1, 2, 3].map(|i| c.a(i));
    if name == 0 {
        return errors::NO_MEMORY;
    }
    if !super::pools::is_part(part) {
        return errors::ILLEGAL_ARGUMENT;
    }
    if attributes & !ATTRIBUTES != 0 {
        return errors::ILLEGAL_ATTRIBUTE;
    }
    let mut start = 0;
    if size > 0 {
        let Some(buffer) = c.allocate(size, attributes & FROM_ABOVE != 0, 256) else {
            return errors::NO_MEMORY;
        };
        start = buffer;
    }
    let name = c.name(name);
    let uid = c.kernel.add(object::PIPE, name, [attributes, start, size]);
    uid.unwrap_or_else(|| {
        if size > 0 {
            c.free(start);
        }
        errors::NO_MEMORY
    })
}

pub fn delete(c: &mut Console) -> u32 {
    let uid = c.a(0);
    let Some(pipe) = c.kernel.remove(object::PIPE, uid) else {
        return errors::UNKNOWN_PIPE;
    };
    if pipe.values[2] > 0 {
        c.free(pipe.values[1]);
    }
    c.move_through_pipe(uid);
    0
}

pub fn send(c: &mut Console) -> u32 {
    let sent = Order::new(c).and_then(|order| Ok((c.send_now(&order)?, order)));
    match sent {
        Ok((true, _)) => 0,
        Ok((false, order)) => {
            c.write_result(order.result, 0);
            let is_waited_for = c.count_waiting(wait::PIPE_EMPTY, order.uid) > 0;
            let result = c.sleep_for(wait::PIPE_FULL, order.uid, order.wanted(), c.a(5));
            if is_waited_for {
                c.move_through_pipe(order.uid);
            }
            result
        }
        Err(error) => error,
    }
}

pub fn try_send(c: &mut Console) -> u32 {
    match Order::new(c).and_then(|order| c.send_now(&order)) {
        Ok(true) => 0,
        Ok(false) => errors::PIPE_FULL,
        Err(error) => error,
    }
}

pub fn receive(c: &mut Console) -> u32 {
    let received = Order::new(c).and_then(|order| Ok((c.receive_now(&order)?, order)));
    match received {
        Ok((true, _)) => 0,
        Ok((false, order)) => {
            c.write_result(order.result, 0);
            let result = c.sleep_for(wait::PIPE_EMPTY, order.uid, order.wanted(), c.a(5));
            c.move_through_pipe(order.uid);
            result
        }
        Err(error) => error,
    }
}

pub fn try_receive(c: &mut Console) -> u32 {
    match Order::new(c).and_then(|order| c.receive_now(&order)) {
        Ok(true) => 0,
        Ok(false) => errors::PIPE_EMPTY,
        Err(error) => error,
    }
}

pub fn cancel(c: &mut Console) -> u32 {
    let (uid, senders, receivers) = (c.a(0), c.a(1), c.a(2));
    let Some(pipe) = c.kernel.object(object::PIPE, uid) else {
        return errors::UNKNOWN_PIPE;
    };
    pipe.values[3] = 0;
    pipe.values[4] = 0;
    c.cancel_waits(wait::PIPE_FULL, uid, senders);
    c.cancel_waits(wait::PIPE_EMPTY, uid, receivers);
    0
}

pub fn refer(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    let Some(pipe) = c.kernel.object(object::PIPE, uid).copied() else {
        return errors::UNKNOWN_PIPE;
    };
    let [attributes, _, size, used, ..] = pipe.values;
    let [senders, receivers] =
        [wait::PIPE_FULL, wait::PIPE_EMPTY].map(|kind| c.count_waiting(kind, uid));
    let values = [
        attributes,
        size,
        size.saturating_sub(used),
        senders,
        receivers,
    ];
    c.refer(to, &pipe.name, &values);
    0
}

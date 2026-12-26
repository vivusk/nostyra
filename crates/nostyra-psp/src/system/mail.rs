//! Mailboxes: threads send each other messages without copying them. A message begins with a
//! word for the system, where it writes the address of the next one, and a byte for its
//! priority. The last one points to the first.

use super::sync::BY_PRIORITY;
use super::{errors, object, wait};
use crate::console::Console;

/// Important messages, with a small number, get in front of others.
const SORTED: u32 = 0x400;
const ATTRIBUTES: u32 = 0x5FF;

const MOST: u32 = crate::memory::RAM as u32 / 8;

// Attributes, count, first message, last message.

impl Console {
    pub fn next_message(&mut self, uid: u32) -> Option<u32> {
        let [_, count, first, last, ..] = self.kernel.object(object::MAILBOX, uid)?.values;
        let left = count.checked_sub(1)?;
        let next = self.read_word(first);
        if left > 0 {
            self.write_word(last, next);
        }
        let mailbox = self.kernel.object(object::MAILBOX, uid)?;
        mailbox.values[1] = left;
        mailbox.values[2] = if left > 0 { next } else { 0 };
        if left == 0 {
            mailbox.values[3] = 0;
        }
        Some(first)
    }

    /// The message after which a new one comes, or the last one if it is the first.
    fn message_before(&mut self, message: u32, values: [u32; 4]) -> (u32, bool) {
        let [attributes, count, first, last] = values;
        if attributes & SORTED == 0 {
            return (last, false);
        }
        let mine = self.read_byte(message.wrapping_add(4));
        let (mut before, mut at) = (last, first);
        // More than that are not in memory, whatever the count says.
        for i in 0..count.min(MOST) {
            self.spend(8);
            if self.read_byte(at.wrapping_add(4)) > mine {
                return (before, i == 0);
            }
            before = at;
            at = self.read_word(at);
        }
        (last, false)
    }
}

pub fn create(c: &mut Console) -> u32 {
    let (name, attributes) = (c.a(0), c.a(1));
    if name == 0 {
        return errors::ERROR;
    }
    if attributes & !ATTRIBUTES != 0 {
        return errors::ILLEGAL_ATTRIBUTE;
    }
    let name = c.name(name);
    let uid = c.kernel.add(object::MAILBOX, name, [attributes]);
    uid.unwrap_or(errors::NO_MEMORY)
}

pub fn delete(c: &mut Console) -> u32 {
    let uid = c.a(0);
    if c.kernel.remove(object::MAILBOX, uid).is_none() {
        return errors::UNKNOWN_MAILBOX;
    }
    c.serve(wait::MAILBOX, uid);
    0
}

pub fn send(c: &mut Console) -> u32 {
    let (uid, message) = (c.a(0), c.a(1));
    let Some(mailbox) = c.kernel.object(object::MAILBOX, uid) else {
        return errors::UNKNOWN_MAILBOX;
    };
    let [attributes, count, first, last, ..] = mailbox.values;
    let waiting = c.waiting(wait::MAILBOX, uid, attributes & BY_PRIORITY != 0);
    if let Some(&number) = waiting.first() {
        // It goes there without a stop.
        let to = c.kernel.threads[number].wait.wanted[0];
        c.write_word(to, message);
        c.wake(number, 0);
        return 0;
    }
    let (mut new_first, mut new_last) = (message, message);
    if count == 0 {
        c.write_word(message, message);
    } else {
        let (before, is_first) = c.message_before(message, [attributes, count, first, last]);
        let next = if is_first { first } else { c.read_word(before) };
        c.write_word(message, next);
        c.write_word(before, message);
        if !is_first {
            new_first = first;
        }
        if is_first || before != last {
            new_last = last;
        }
    }
    if let Some(mailbox) = c.kernel.object(object::MAILBOX, uid) {
        mailbox.values[1] = count.saturating_add(1);
        mailbox.values[2] = new_first;
        mailbox.values[3] = new_last;
    }
    0
}

pub fn receive(c: &mut Console) -> u32 {
    let (uid, to, timeout) = (c.a(0), c.a(1), c.a(2));
    if c.kernel.object(object::MAILBOX, uid).is_none() {
        return errors::UNKNOWN_MAILBOX;
    }
    if let Some(message) = c.next_message(uid) {
        c.write_word(to, message);
        return 0;
    }
    c.sleep_for(wait::MAILBOX, uid, [to, 0, 0, 0], timeout)
}

pub fn poll(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    if c.kernel.object(object::MAILBOX, uid).is_none() {
        return errors::UNKNOWN_MAILBOX;
    }
    let Some(message) = c.next_message(uid) else {
        return errors::MAILBOX_EMPTY;
    };
    c.write_word(to, message);
    0
}

pub fn cancel(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    if c.kernel.object(object::MAILBOX, uid).is_none() {
        return errors::UNKNOWN_MAILBOX;
    }
    c.cancel_waits(wait::MAILBOX, uid, to);
    0
}

pub fn refer(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    let Some(mailbox) = c.kernel.object(object::MAILBOX, uid).copied() else {
        return errors::UNKNOWN_MAILBOX;
    };
    let [attributes, count, first, ..] = mailbox.values;
    let waiting = c.count_waiting(wait::MAILBOX, uid);
    c.refer(to, &mailbox.name, &[attributes, waiting, count, first]);
    0
}

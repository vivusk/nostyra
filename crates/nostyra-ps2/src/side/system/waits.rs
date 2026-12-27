//! Semaphores, event flags and mailboxes.

use super::threads::Wait;
use super::{enter, entry, error, Side};

/// The longest list of messages that is followed.
const MESSAGES: usize = 4096;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Sema {
    about: [u32; 4],
    count: u32,
}

kept!(Sema { about, count });

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Events {
    about: [u32; 3],
    bits: u32,
}

kept!(Events { about, bits });

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Mailbox {
    about: [u32; 2],
    messages: std::collections::VecDeque<u32>,
}

kept!(Mailbox { about, messages });

mod how {
    pub const ANY: u32 = 1;
    pub const CLEAR: u32 = 0x10;
}
/// More than one thread may wait for the same events.
const MANY: u32 = 2;
/// Threads wait by priority; messages have one.
const BY_PRIORITY: u32 = 1;
const MESSAGE_PRIORITY: u32 = 4;

fn fits(bits: u32, wanted: u32, mode: u32) -> bool {
    if mode & how::ANY != 0 {
        bits & wanted != 0
    } else {
        bits & wanted == wanted
    }
}

impl Side {
    /// Out of those that wait, the one whose turn it is.
    pub(crate) fn next_waiting(
        &self,
        by_priority: bool,
        fits: impl Fn(&Wait) -> bool,
    ) -> Option<usize> {
        let waiting = self.waiting(fits);
        if by_priority {
            let priority = |number: &usize| {
                let thread = self.system.threads[*number].as_ref();
                thread.map_or(u32::MAX, |thread| thread.priority)
            };
            return waiting.into_iter().min_by_key(priority);
        }
        waiting.into_iter().next()
    }

    fn all_deleted(&mut self, fits: impl Fn(&Wait) -> bool) {
        for number in self.waiting(fits) {
            self.go_on(number, error::DELETED);
        }
    }

    // ---- semaphores ----

    pub(crate) fn create_sema(&mut self, at: u32) -> u32 {
        let about: [u32; 4] = std::array::from_fn(|i| self.read32(at.wrapping_add(i as u32 * 4)));
        let count = about[2];
        enter(&mut self.system.semas, Sema { about, count })
    }

    pub(crate) fn delete_sema(&mut self, number: u32) -> u32 {
        if entry(&mut self.system.semas, number).is_none() {
            return error::NO_SEMA;
        }
        self.system.semas[number as usize] = None;
        self.all_deleted(|wait| *wait == Wait::Sema(number));
        0
    }

    pub(crate) fn signal_sema(&mut self, number: u32) -> u32 {
        let Some(sema) = entry(&mut self.system.semas, number) else {
            return error::NO_SEMA;
        };
        let by_priority = sema.about[0] & BY_PRIORITY != 0;
        let next = self.next_waiting(by_priority, |wait| *wait == Wait::Sema(number));
        if let Some(thread) = next {
            self.go_on(thread, 0);
            return 0;
        }
        match entry(&mut self.system.semas, number) {
            Some(sema) if sema.count as i32 >= sema.about[3] as i32 => error::SEMA_FULL,
            Some(sema) => {
                sema.count += 1;
                0
            }
            None => error::NO_SEMA,
        }
    }

    pub(crate) fn wait_sema(&mut self, number: u32, may_wait: bool) -> Option<u32> {
        match entry(&mut self.system.semas, number) {
            None => Some(error::NO_SEMA),
            Some(sema) if sema.count as i32 > 0 => {
                sema.count -= 1;
                Some(0)
            }
            Some(_) if !may_wait => Some(error::SEMA_ZERO),
            Some(_) => {
                self.wait_for(Wait::Sema(number));
                None
            }
        }
    }

    pub(crate) fn refer_sema(&mut self, number: u32, at: u32) -> u32 {
        let waiting = self.waiting(|wait| *wait == Wait::Sema(number)).len() as u32;
        let Some(sema) = entry(&mut self.system.semas, number) else {
            return error::NO_SEMA;
        };
        let [a, b, c, d] = sema.about;
        let words = [a, b, c, d, sema.count, waiting];
        self.give_all(at, &words);
        0
    }

    // ---- event flags ----

    pub(crate) fn create_events(&mut self, at: u32) -> u32 {
        let about: [u32; 3] = std::array::from_fn(|i| self.read32(at.wrapping_add(i as u32 * 4)));
        let bits = about[2];
        enter(&mut self.system.events, Events { about, bits })
    }

    pub(crate) fn delete_events(&mut self, number: u32) -> u32 {
        if entry(&mut self.system.events, number).is_none() {
            return error::NO_EVENT;
        }
        self.system.events[number as usize] = None;
        self.all_deleted(|wait| matches!(wait, Wait::Event(id, ..) if *id == number));
        0
    }

    pub(crate) fn set_events(&mut self, number: u32, bits: u32) -> u32 {
        let Some(events) = entry(&mut self.system.events, number) else {
            return error::NO_EVENT;
        };
        events.bits |= bits;
        for thread in self.waiting(|wait| matches!(wait, Wait::Event(id, ..) if *id == number)) {
            let wait = self.system.threads[thread].as_ref().map(|t| t.wait);
            let Some(Wait::Event(_, wanted, mode, to)) = wait else {
                continue;
            };
            let Some(events) = entry(&mut self.system.events, number) else {
                break;
            };
            let bits = events.bits;
            if fits(bits, wanted, mode) {
                if mode & how::CLEAR != 0 {
                    events.bits = 0;
                }
                self.give(to, bits);
                self.go_on(thread, 0);
            }
        }
        0
    }

    pub(crate) fn clear_events(&mut self, number: u32, kept: u32) -> u32 {
        match entry(&mut self.system.events, number) {
            Some(events) => {
                events.bits &= kept;
                0
            }
            None => error::NO_EVENT,
        }
    }

    pub(crate) fn wait_events(&mut self, about: [u32; 4], may_wait: bool) -> Option<u32> {
        let [number, wanted, mode, to] = about;
        let already = !self
            .waiting(|wait| matches!(wait, Wait::Event(id, ..) if *id == number))
            .is_empty();
        let Some(events) = entry(&mut self.system.events, number) else {
            return Some(error::NO_EVENT);
        };
        let bits = events.bits;
        if fits(bits, wanted, mode) {
            if mode & how::CLEAR != 0 {
                events.bits = 0;
            }
            self.give(to, bits);
            return Some(0);
        }
        if !may_wait {
            self.give(to, bits);
            return Some(error::EVENT_NOT_SET);
        }
        if already && events.about[0] & MANY == 0 {
            return Some(error::EVENT_USED);
        }
        self.wait_for(Wait::Event(number, wanted, mode, to));
        None
    }

    pub(crate) fn refer_events(&mut self, number: u32, at: u32) -> u32 {
        let waiting = self.waiting(|wait| matches!(wait, Wait::Event(id, ..) if *id == number));
        let waiting = waiting.len() as u32;
        let Some(events) = entry(&mut self.system.events, number) else {
            return error::NO_EVENT;
        };
        let [a, b, c] = events.about;
        let words = [a, b, c, events.bits, waiting];
        self.give_all(at, &words);
        0
    }

    // ---- mailboxes ----

    pub(crate) fn create_box(&mut self, at: u32) -> u32 {
        let about = [self.read32(at), self.read32(at.wrapping_add(4))];
        let messages = Default::default();
        enter(&mut self.system.boxes, Mailbox { about, messages })
    }

    pub(crate) fn delete_box(&mut self, number: u32) -> u32 {
        if entry(&mut self.system.boxes, number).is_none() {
            return error::NO_BOX;
        }
        self.system.boxes[number as usize] = None;
        self.all_deleted(|wait| matches!(wait, Wait::Mail(id, _) if *id == number));
        0
    }

    pub(crate) fn send(&mut self, number: u32, message: u32) -> u32 {
        let Some(mailbox) = entry(&mut self.system.boxes, number) else {
            return error::NO_BOX;
        };
        let [kind, _] = mailbox.about;
        let mine = |wait: &Wait| matches!(wait, Wait::Mail(id, _) if *id == number);
        if let Some(thread) = self.next_waiting(kind & BY_PRIORITY != 0, mine) {
            let wait = self.system.threads[thread].as_ref().map(|t| t.wait);
            if let Some(Wait::Mail(_, to)) = wait {
                self.give(to, message);
            }
            self.go_on(thread, 0);
            return 0;
        }
        let mut place = usize::MAX;
        if kind & MESSAGE_PRIORITY != 0 {
            let messages = mailbox_messages(self, number);
            let own = self.read8(message.wrapping_add(4));
            let priorities: Vec<u8> = messages
                .iter()
                .map(|at| self.read8(at.wrapping_add(4)))
                .collect();
            let later = priorities.iter().position(|priority| *priority > own);
            place = later.unwrap_or(usize::MAX);
        }
        if let Some(mailbox) = entry(&mut self.system.boxes, number) {
            let messages = &mut mailbox.messages;
            if messages.len() < MESSAGES {
                messages.insert(place.min(messages.len()), message);
            }
        }
        0
    }

    pub(crate) fn receive(&mut self, to: u32, number: u32, may_wait: bool) -> Option<u32> {
        let Some(mailbox) = entry(&mut self.system.boxes, number) else {
            return Some(error::NO_BOX);
        };
        if let Some(message) = mailbox.messages.pop_front() {
            self.give(to, message);
            return Some(0);
        }
        if !may_wait {
            return Some(error::NO_MESSAGE);
        }
        self.wait_for(Wait::Mail(number, to));
        None
    }

    pub(crate) fn refer_box(&mut self, number: u32, at: u32) -> u32 {
        let waiting = self.waiting(|wait| matches!(wait, Wait::Mail(id, _) if *id == number));
        let waiting = waiting.len() as u32;
        let Some(mailbox) = entry(&mut self.system.boxes, number) else {
            return error::NO_BOX;
        };
        let words = [
            mailbox.about[0],
            mailbox.about[1],
            waiting,
            mailbox.messages.len() as u32,
            mailbox.messages.front().copied().unwrap_or(0),
        ];
        self.give_all(at, &words);
        0
    }
}

fn mailbox_messages(side: &mut Side, number: u32) -> Vec<u32> {
    entry(&mut side.system.boxes, number)
        .map(|mailbox| mailbox.messages.iter().copied().collect())
        .unwrap_or_default()
}

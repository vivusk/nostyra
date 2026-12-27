//! The mailbox between the two processors. The program leaves the address of an order, IOS
//! says that it took it, and some time later gives the address back with the answer inside.

use std::collections::VecDeque;

use super::ios::MOST_ORDERS;
use super::radio::REPORTS;
use crate::console::{Console, Event};

const ORDER: u32 = 0;
const CONTROL: u32 = 4;
const ANSWER: u32 = 8;

/// Bits of the control register, from the main processor's side.
mod control {
    /// There is an order.
    pub const SEND: u32 = 1;
    /// The order was taken. Writing a one clears it, as with the next one.
    pub const TAKEN: u32 = 2;
    /// There is an answer.
    pub const ANSWERED: u32 = 4;
    /// The program is done with the answer.
    pub const READY: u32 = 8;
    /// Lets the two flags call the processor.
    pub const CALLS: u32 = 0x30;
}

/// How long IOS needs to see an order, and for one that asks for no work: guesses, some
/// thousandths of a picture. Nothing in a game showed that it matters.
const TO_TAKE: u64 = 3_000;
pub const TO_ANSWER: u64 = 30_000;

/// The size of an order in memory.
pub const ORDER_BYTES: usize = 0x20;

/// An order that was done, but the program does not know yet.
#[derive(Default)]
pub(super) struct Answer {
    pub due: u64,
    pub order: u32,
    pub result: i32,
}

#[derive(Default)]
pub struct Mailbox {
    pub(super) order: u32,
    pub(super) answer: u32,
    pub(super) flags: u32,
    /// The answer before was looked at.
    pub(super) ready: bool,
    /// Orders on their way, and when they arrive.
    pub(super) orders: VecDeque<(u64, u32)>,
    pub(super) answers: Vec<Answer>,
}

impl Mailbox {
    pub fn read(&self, at: u32) -> u32 {
        match at {
            ORDER => self.order,
            CONTROL => self.flags,
            ANSWER => self.answer,
            _ => 0,
        }
    }

    pub fn write(&mut self, at: u32, value: u32, now: u64) {
        match at {
            ORDER => self.order = value,
            CONTROL => {
                let kept = self.flags & !value & (control::TAKEN | control::ANSWERED);
                self.flags = kept | value & control::CALLS;
                self.ready |= value & control::READY != 0;
                // More than any program has under way: a damaged one.
                if value & control::SEND != 0 && self.orders.len() < MOST_ORDERS {
                    self.orders.push_back((now + TO_TAKE, self.order));
                }
            }
            _ => {}
        }
    }

    pub fn calls(&self) -> bool {
        // Each flag has its switch three bits above, and they are crossed.
        let taken = self.flags & (control::TAKEN | 0x20) == control::TAKEN | 0x20;
        let answered = self.flags & (control::ANSWERED | 0x10) == control::ANSWERED | 0x10;
        taken || answered
    }

    /// The program will hear `result` at `due`.
    pub fn answer(&mut self, order: u32, result: i32, due: u64) {
        let place = self.answers.partition_point(|answer| answer.due <= due);
        self.answers.insert(place, Answer { due, order, result });
    }

    /// A program that does not look at answers gets no more of them.
    fn has_room(&self) -> bool {
        self.answers.len() < 4 * MOST_ORDERS
    }

    fn can_answer(&self) -> bool {
        self.ready && self.flags & control::ANSWERED == 0
    }

    /// When there is something to do next.
    fn due(&self) -> Option<u64> {
        let order = self.orders.front().map(|(due, _)| *due);
        let order = order.filter(|_| self.flags & control::TAKEN == 0 && self.has_room());
        let answer = self.answers.first().map(|answer| answer.due);
        let answer = answer.filter(|_| self.can_answer());
        order.into_iter().chain(answer).min()
    }

    fn take_order(&mut self, now: u64) -> Option<u32> {
        if self.flags & control::TAKEN != 0 || !self.has_room() {
            return None;
        }
        let (_, order) = self.orders.pop_front_if(|(due, _)| *due <= now)?;
        self.flags |= control::TAKEN;
        Some(order)
    }

    fn take_answer(&mut self, now: u64) -> Option<Answer> {
        if !self.can_answer() || self.answers.first()?.due > now {
            return None;
        }
        let answer = self.answers.remove(0);
        self.ready = false;
        self.flags |= control::ANSWERED;
        self.answer = answer.order;
        Some(answer)
    }
}

impl Console {
    /// The remotes say how they are held.
    pub fn radio(&mut self, due: u64) {
        let next = due + self.hw.model.hz() / REPORTS;
        self.schedule(Event::Radio, next.saturating_sub(self.now()).max(1));
        if let Some(mut wii) = self.wii.take() {
            wii.ios.radio.moment(&self.ram);
            wii.ios.deliver_radio(self);
            let has_answers = !wii.ios.done.is_empty();
            self.wii = Some(wii);
            if has_answers {
                self.mail();
            }
        }
    }

    /// Sets the clock for what the mailbox does next.
    pub(super) fn await_mail(&mut self) {
        let due = self.wii.as_ref().and_then(|wii| wii.mailbox.due());
        match due {
            // Never at once: a slice without any time still runs a block when it looks for
            // waiting loops.
            Some(due) => self.schedule(Event::Mail, due.saturating_sub(self.now()).max(1)),
            None => self.cancel(Event::Mail),
        }
    }

    /// Something in the mailbox is due.
    pub fn mail(&mut self) {
        let now = self.now();
        let Some(mut wii) = self.wii.take() else {
            return;
        };
        if let Some(order) = wii.mailbox.take_order(now) {
            if let Some((result, cycles)) = wii.ios.obey(self, order) {
                wii.mailbox.answer(order, result, now + cycles);
            }
        }
        for (order, result) in wii.ios.done.drain(..) {
            wii.mailbox.answer(order, result, now + TO_ANSWER);
        }
        if let Some(answer) = wii.mailbox.take_answer(now) {
            // The answer lies over the order: the kind of order moves back.
            if let Some(words) = self.ram_block(answer.order, ORDER_BYTES) {
                words.copy_within(0..4, 8);
                words[0..4].copy_from_slice(&8u32.to_be_bytes());
                words[4..8].copy_from_slice(&answer.result.to_be_bytes());
            }
        }
        wii.look_for_mail();
        self.wii = Some(wii);
        self.await_mail();
        self.look_for_interrupts();
    }
}

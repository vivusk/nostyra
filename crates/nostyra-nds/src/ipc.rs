//! How the processors talk to each other: IPCSYNC and the two queues.

use nostyra_core_kit::state_fields;

use crate::console::Console;
use crate::interrupts::line;

const LENGTH: usize = 16;

/// What one processor sends to the other.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Queue {
    words: [u32; LENGTH],
    first: u8,
    count: u8,
    /// The word that was read last.
    last: u32,
}

state_fields!(Queue: words, first, count, last);

impl Queue {
    fn push(&mut self, value: u32) {
        self.words[usize::from(self.first + self.count) % LENGTH] = value;
        self.count += 1;
    }

    fn pop(&mut self) -> u32 {
        self.last = self.words[usize::from(self.first) % LENGTH];
        self.first = (self.first + 1) % LENGTH as u8;
        self.count -= 1;
        self.last
    }

    fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn is_full(&self) -> bool {
        usize::from(self.count) >= LENGTH
    }

    /// Brings values of a damaged state back into reach.
    pub fn repair(&mut self) {
        self.first %= LENGTH as u8;
        self.count = self.count.min(LENGTH as u8);
    }
}

/// Index: the processor whose register it is, or who sends.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Ipc {
    pub sync: [u16; 2],
    control: [u16; 2],
    pub queues: [Queue; 2],
}

state_fields!(Ipc: sync, control, queues);

const SENT_INTERRUPT: u16 = 1 << 2;
const RECEIVED_INTERRUPT: u16 = 1 << 10;
const ERROR: u16 = 1 << 14;
const ENABLED: u16 = 1 << 15;

impl Ipc {
    pub fn read_sync(&self, side: usize) -> u32 {
        u32::from(self.sync[side] & 0x4F00 | self.sync[side ^ 1] >> 8 & 15)
    }

    pub fn read_control(&self, side: usize) -> u32 {
        let (sends, receives) = (&self.queues[side], &self.queues[side ^ 1]);
        u32::from(self.control[side])
            | u32::from(sends.is_empty())
            | u32::from(sends.is_full()) << 1
            | u32::from(receives.is_empty()) << 8
            | u32::from(receives.is_full()) << 9
    }
}

impl Console {
    pub(crate) fn write_ipc_sync(&mut self, side: usize, value: u32) {
        self.ipc.sync[side] = value as u16 & 0x4F00;
        if value >> 13 & 1 != 0 && self.ipc.sync[side ^ 1] >> 14 & 1 != 0 {
            self.request(side ^ 1, line::IPC_SYNC);
        }
        self.end_turn(side);
    }

    pub(crate) fn write_ipc_control(&mut self, side: usize, value: u32) {
        let value = value as u16;
        let old = self.ipc.control[side];
        if value >> 3 & 1 != 0 && !self.ipc.queues[side].is_empty() {
            self.ipc.queues[side] = Queue::default();
            if old & SENT_INTERRUPT != 0 {
                self.request(side, line::IPC_SENT);
            }
        }
        let kept = SENT_INTERRUPT | RECEIVED_INTERRUPT | ENABLED;
        self.ipc.control[side] = value & kept | old & !value & ERROR;
        let rises = value & !old;
        if rises & SENT_INTERRUPT != 0 && self.ipc.queues[side].is_empty() {
            self.request(side, line::IPC_SENT);
        }
        if rises & RECEIVED_INTERRUPT != 0 && !self.ipc.queues[side ^ 1].is_empty() {
            self.request(side, line::IPC_RECEIVED);
        }
        self.end_turn(side);
    }

    pub(crate) fn send_ipc(&mut self, side: usize, value: u32) {
        if self.ipc.control[side] & ENABLED == 0 {
            return;
        }
        if self.ipc.queues[side].is_full() {
            self.ipc.control[side] |= ERROR;
            return;
        }
        let was_empty = self.ipc.queues[side].is_empty();
        self.ipc.queues[side].push(value);
        if was_empty && self.ipc.control[side ^ 1] & RECEIVED_INTERRUPT != 0 {
            self.request(side ^ 1, line::IPC_RECEIVED);
        }
        self.end_turn(side);
    }

    pub(crate) fn receive_ipc(&mut self, side: usize) -> u32 {
        let other = side ^ 1;
        let queue = &mut self.ipc.queues[other];
        if queue.is_empty() {
            self.ipc.control[side] |= ERROR;
            return queue.last;
        }
        if self.ipc.control[side] & ENABLED == 0 {
            return queue.words[usize::from(queue.first) % LENGTH];
        }
        let value = queue.pop();
        if queue.is_empty() && self.ipc.control[other] & SENT_INTERRUPT != 0 {
            self.request(other, line::IPC_SENT);
        }
        self.end_turn(side);
        value
    }
}

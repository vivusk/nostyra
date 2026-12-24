//! Controllers and memory cards in the built-in BIOS.
//!
//! The original talks to the devices byte by byte in its interrupt handler. This one does
//! the whole exchange at once, when the picture is over. Requests for the cards are kept in
//! memory until then, and their events come from the handler, as programs expect.

use crate::bios::{place, reg, stub, stub_address};
use crate::card::{NEW, SECTORS};
use crate::console::Console;
use crate::interrupts::line;

/// Events that tell about cards.
const LOW_LEVEL: u32 = 0xF000_0011;
const HIGH_LEVEL: u32 = 0xF400_0001;
const DONE: u32 = 4;
const NEW_CARD: u32 = 0x2000;
const NO_CARD: u32 = 0x100;
const FAILED: u32 = 0x8000;

/// What a card was asked to do.
mod request {
    pub const NOTHING: u32 = 0;
    pub const READ: u32 = 1;
    pub const WRITE: u32 = 2;
    pub const INFO: u32 = 3;
    pub const LOAD: u32 = 4;
    pub const TEST: u32 = 5;
    /// A file: all is done but the news.
    pub const FILE: u32 = 6;
    /// What functions for files do first: a look at the card.
    pub const VISIT: u32 = 7;
}

/// Offsets of the parts of a request.
const PORT: u32 = 4;
const SECTOR: u32 = 8;
const ADDRESS: u32 = 12;

/// What a card is doing, for programs that ask.
mod card_status {
    pub const READY: u32 = 1;
    pub const READING: u32 = 2;
    pub const WRITING: u32 = 4;
    pub const ASKING: u32 = 8;
    pub const FAILED: u32 = 0x21;
}

/// Bytes that a controller sends at most, with the state in front.
const PAD_BUFFER: u32 = 0x22;

impl Console {
    pub(crate) fn port_function(&mut self, number: u32, pc: u32) {
        match number {
            0x12 => {
                let buffers = [0, 1, 2, 3].map(|i| self.arg(i));
                self.start_pads(buffers);
                self.give(1);
            }
            0x13 | 0x4B => {
                self.start_port_handler();
                self.give(1);
            }
            0x14 | 0x4C => {
                self.poke32(place::PORTS_STARTED, 0);
                self.dequeue_handler(2, place::PORT_ELEMENT);
                self.give(1);
            }
            0x15 => {
                if self.arg(0) & !1 != 0x2000_0000 {
                    return self.give(0);
                }
                let (first, size) = (place::OWN_PAD_BUFFERS, PAD_BUFFER);
                self.start_pads([first, size, first + 0x24, size]);
                self.poke32(place::PAD_TARGET, self.arg(1));
                self.start_port_handler();
                self.give(2);
            }
            0x16 => {
                let buttons = self.old_buttons();
                self.give(buttons);
            }
            0x4A => {
                self.poke32(place::PADS_ENABLED, u32::from(self.arg(0) != 0));
                self.poke32(place::CARD_REQUEST, request::NOTHING);
                self.poke32(place::CARD_VISITED, 0);
                for slot in 0..2 {
                    self.poke32(place::CARD_STATUS + 4 * slot, card_status::READY);
                }
                self.give(1);
            }
            0x4D => {
                self.ask_card(request::INFO, self.arg(0), 0, 0);
            }
            0x4E | 0x4F => {
                let (port, sector, address) = (self.arg(0), self.arg(1), self.arg(2));
                if sector > SECTORS {
                    return self.give(0);
                }
                let kind = if number == 0x4E {
                    request::WRITE
                } else {
                    request::READ
                };
                self.ask_card(kind, port, sector, address);
            }
            0x50 => {
                self.poke32(place::CARD_IGNORES_NEW, 1);
                self.give(1);
            }
            0x58 => self.give(self.peek32(place::CARD_CHANNEL)),
            0x5B => {
                let old = self.peek32(place::PAD_CLEARS);
                self.poke32(place::PAD_CLEARS, self.arg(0));
                self.give(old);
            }
            0x5C | 0x5D => {
                let status = self.peek32(place::CARD_STATUS + 4 * (self.arg(0) & 1));
                let is_busy = status & 0xF != card_status::READY;
                if number == 0x5D && is_busy {
                    return self.wait_at(pc);
                }
                self.give(status);
            }
            _ => self.give(0),
        }
    }

    /// Requests from the table of A functions.
    pub(crate) fn card_function(&mut self, number: u32) {
        let port = self.arg(0);
        match number {
            0xAC => self.ask_card(request::LOAD, port, 0, 0),
            0xAF => self.ask_card(request::TEST, port, 0x3F, 0),
            _ => self.ask_card(request::INFO, port, 0, 0),
        }
    }

    fn ask_card(&mut self, kind: u32, port: u32, sector: u32, address: u32) {
        if self.peek32(place::CARD_REQUEST) != request::NOTHING {
            return self.give(0);
        }
        for (i, value) in [kind, port, sector, address].into_iter().enumerate() {
            self.poke32(place::CARD_REQUEST + 4 * i as u32, value);
        }
        let status = match kind {
            request::WRITE | request::TEST => card_status::WRITING,
            request::INFO => card_status::ASKING,
            _ => card_status::READING,
        };
        self.poke32(place::CARD_STATUS + (port >> 2 & 4), status);
        self.give(1);
    }

    /// A file was read or written without waiting: its events come later.
    pub(crate) fn announce_card_file(&mut self, port: u32, file: u32) {
        self.ask_card(request::FILE, port, file, 0);
    }

    /// Whether a function for files has to wait: for its turn, and until the card was
    /// looked at. Programs count on the events that come with it.
    pub(crate) fn waits_for_card(&mut self, port: u32) -> bool {
        if !self.lets_interrupts_in() || self.peek32(place::PORTS_STARTED) == 0 {
            return false;
        }
        if self.peek32(place::CARD_REQUEST) != request::NOTHING {
            return true;
        }
        let was_visited = self.peek32(place::CARD_VISITED) != 0;
        self.poke32(place::CARD_VISITED, u32::from(!was_visited));
        if !was_visited {
            self.ask_card(request::VISIT, port, 0, 0);
        }
        !was_visited
    }

    fn start_pads(&mut self, [first, first_size, second, second_size]: [u32; 4]) {
        self.poke32(place::PAD_BUFFERS, first);
        self.poke32(place::PAD_BUFFERS + 4, second);
        self.poke32(place::PADS_ENABLED, 1);
        self.poke32(place::PAD_TARGET, 0);
        self.fill(first, 0, first_size.min(PAD_BUFFER));
        self.fill(second, 0, second_size.min(PAD_BUFFER));
    }

    fn start_port_handler(&mut self) {
        self.poke32(place::PAD_CLEARS, 1);
        self.poke32(place::PORTS_STARTED, 1);
        self.dequeue_handler(2, place::PORT_ELEMENT);
        self.poke32(place::PORT_ELEMENT + 4, stub_address(stub::PORT_HANDLER));
        self.poke32(place::PORT_ELEMENT + 8, stub_address(stub::PORT_CHECK));
        self.poke32(place::PORT_ELEMENT + 12, 0);
        self.enqueue_handler(2, place::PORT_ELEMENT);
        let mask = self.peek_io(0x1F80_1074);
        self.poke_io(0x1F80_1074, mask | 1 << line::VBLANK);
    }

    /// The picture is over: reads the controllers, and does what a card was asked to do.
    pub(crate) fn handle_ports(&mut self) {
        self.push_return();
        if self.peek32(place::PADS_ENABLED) != 0 {
            for port in 0..2 {
                self.read_pad(port);
            }
            let target = self.peek32(place::PAD_TARGET);
            if target != 0 {
                let buttons = self.old_buttons();
                self.poke32(target, buttons);
            }
        }
        self.cpu.r[reg::S0 + 2] = 0;
        self.cpu.r[reg::S0 + 3] = 0;
        self.answer_card_request();
        self.tell_about_card();
    }

    /// Delivers the events of the finished request, one after the other: how it went is in
    /// S2, whom to tell is in S3, and the file in S4.
    pub(crate) fn tell_about_card(&mut self) {
        let spec = self.cpu.r[reg::S0 + 2];
        let to = self.cpu.r[reg::S0 + 3];
        let class = match to.trailing_zeros() {
            _ if spec == 0 => 0,
            0 => LOW_LEVEL,
            1 => HIGH_LEVEL,
            2 => self.cpu.r[reg::S0 + 4],
            _ => 0,
        };
        if spec != 0 && to & 7 != 0 {
            self.cpu.r[reg::S0 + 3] = to & (to - 1);
            self.cpu.r[reg::RA] = stub_address(stub::PORT_NEXT);
            return self.deliver_event(class, spec, 0);
        }
        self.pop_return();
        if self.peek32(place::PAD_CLEARS) != 0 {
            self.poke_io(0x1F80_1070, !(1 << line::VBLANK));
        }
        self.give(0);
    }

    fn read_pad(&mut self, port: usize) {
        let buffer = self.peek32(place::PAD_BUFFERS + 4 * port as u32);
        let output = self.peek32(place::PAD_OUTPUT + 8 * port as u32);
        let mut sent = [1, b'B', 0, 0, 0];
        if output != 0 {
            for i in 0..2 {
                sent[3 + i] = self.peek8(output.wrapping_add(i as u32));
            }
        }
        self.ports[port].rest();
        let mut received = [0xFF; PAD_BUFFER as usize + 1];
        let mut count = 0;
        for (i, received) in received.iter_mut().enumerate() {
            let byte = sent.get(i).copied().unwrap_or(0);
            let (answer, goes_on) = self.ports[port].exchange(byte);
            *received = answer;
            count = i;
            if !goes_on {
                break;
            }
        }
        self.ports[port].rest();
        self.clock += 1500 * (count as u64 + 1);
        if count < 3 || received[2] != 0x5A {
            return self.poke8(buffer, 0xFF);
        }
        self.poke8(buffer, 0);
        self.poke8(buffer.wrapping_add(1), received[1]);
        self.poke_bytes(buffer.wrapping_add(2), &received[3..=count.max(2)]);
    }

    /// The buttons of both controllers as the oldest functions give them.
    fn old_buttons(&mut self) -> u32 {
        let mut buttons = 0;
        for port in 0..2 {
            let buffer = place::OWN_PAD_BUFFERS + 0x24 * port;
            let is_fine = self.peek8(buffer) == 0 && self.peek8(buffer + 1) == 0x41;
            let pair = if is_fine {
                self.peek16(buffer + 2).swap_bytes()
            } else {
                0xFFFF
            };
            buttons |= u32::from(pair) << (16 * port);
        }
        buttons
    }

    fn answer_card_request(&mut self) {
        let [kind, port, sector, address] =
            [0, PORT, SECTOR, ADDRESS].map(|offset| self.peek32(place::CARD_REQUEST + offset));
        if kind == request::NOTHING {
            return;
        }
        self.poke32(place::CARD_REQUEST, request::NOTHING);
        self.poke32(place::CARD_CHANNEL, port);
        let ignores_new = self.peek32(place::CARD_IGNORES_NEW) != 0;
        let status_place = place::CARD_STATUS + (port >> 2 & 4);
        let Some(card) = self.card(port) else {
            self.poke32(status_place, card_status::FAILED);
            self.cpu.r[reg::S0 + 2] = NO_CARD;
            self.cpu.r[reg::S0 + 3] = 3;
            self.cpu.r[reg::S0 + 4] = sector;
            return;
        };
        let is_new = card.flags & NEW != 0;
        let (low, high, file) = (1, 2, 4);
        let (spec, to) = match kind {
            request::INFO => (if is_new { NEW_CARD } else { DONE }, low | high),
            request::LOAD => (if card.is_formatted() { DONE } else { NEW_CARD }, high),
            request::TEST => {
                card.flags &= !NEW;
                (DONE, low)
            }
            request::READ | request::WRITE if is_new && !ignores_new => (NEW_CARD, low),
            request::READ | request::WRITE if sector >= SECTORS => (FAILED, low),
            request::READ => {
                let mut content = [0; 0x80];
                content.copy_from_slice(card.sector(sector));
                self.poke_bytes(address, &content);
                (DONE, low)
            }
            request::WRITE => {
                let mut content = [0; 0x80];
                for (i, byte) in content.iter_mut().enumerate() {
                    *byte = self.peek8(address.wrapping_add(i as u32));
                }
                if let Some(card) = self.card(port) {
                    card.flags &= !NEW;
                    card.sector_mut(sector).copy_from_slice(&content);
                }
                (DONE, low)
            }
            request::VISIT => (DONE, low),
            request::FILE => (DONE, low | high | file),
            _ => return,
        };
        if matches!(kind, request::READ | request::WRITE) {
            self.poke32(place::CARD_IGNORES_NEW, 0);
        }
        let status = if spec == DONE || kind == request::INFO {
            card_status::READY
        } else {
            card_status::FAILED
        };
        self.poke32(status_place, status);
        self.cpu.r[reg::S0 + 2] = spec;
        self.cpu.r[reg::S0 + 3] = to;
        self.cpu.r[reg::S0 + 4] = sector;
    }
}

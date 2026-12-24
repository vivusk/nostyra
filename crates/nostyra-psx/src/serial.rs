//! The serial ports: the one for controllers and memory cards, and the one on the back,
//! where nothing is plugged in.

use nostyra_core_kit::state_fields;

use crate::console::Console;
use crate::dma::NEVER;
use crate::interrupts::line;

/// From the end of a byte until the device asks for the next one.
const ANSWER_TIME: u64 = 400;
/// The same while a card looks for a sector.
const SLOW_ANSWER_TIME: u64 = 31_000;
/// How long the device holds its line.
const SIGNAL_TIME: u64 = 100;

mod control {
    pub const SENDS: u16 = 1;
    pub const SELECTS: u16 = 1 << 1;
    pub const ACKNOWLEDGE: u16 = 1 << 4;
    pub const RESET: u16 = 1 << 6;
    pub const INTERRUPT_AFTER_SENDING: u16 = 1 << 10;
    pub const INTERRUPT_AFTER_BYTE: u16 = 1 << 11;
    pub const INTERRUPT_ON_SIGNAL: u16 = 1 << 12;
    pub const SECOND_PORT: u16 = 1 << 13;
}

pub struct Serial {
    mode: u16,
    control: u16,
    speed: u16,
    received: [u8; 8],
    received_count: u8,
    /// The byte on the line, and the one behind it.
    sending: u8,
    waiting: u8,
    has_waiting: bool,
    sent_at: u64,
    signal_at: u64,
    signal_ends: u64,
    has_interrupt: bool,
    /// Mode, control and speed of the port on the back.
    back: [u16; 3],
}
state_fields!(Serial:
    mode, control, speed, received, received_count, sending, waiting, has_waiting, sent_at,
    signal_at, signal_ends, has_interrupt, back,
);

impl Serial {
    pub fn new() -> Self {
        Self {
            mode: 0,
            control: 0,
            speed: 0,
            received: [0; 8],
            received_count: 0,
            sending: 0,
            waiting: 0,
            has_waiting: false,
            sent_at: NEVER,
            signal_at: NEVER,
            signal_ends: NEVER,
            has_interrupt: false,
            back: [0; 3],
        }
    }

    pub fn next(&self) -> u64 {
        self.sent_at.min(self.signal_at).min(self.signal_ends)
    }

    fn byte_time(&self) -> u64 {
        let factor = match self.mode & 3 {
            2 => 16,
            3 => 64,
            _ => 1,
        };
        8 * (u64::from(self.speed) * factor).max(1)
    }

    fn port(&self) -> usize {
        usize::from(self.control & control::SECOND_PORT != 0)
    }

    fn start(&mut self, byte: u8, now: u64) {
        self.sending = byte;
        self.sent_at = now + self.byte_time();
    }

    fn receive(&mut self, byte: u8) {
        let at = usize::from(self.received_count.min(7));
        self.received[at..].fill(byte);
        self.received_count = at as u8 + 1;
    }

    pub fn repair(&mut self) {
        self.received_count = self.received_count.min(8);
    }

    /// The times of what is under way, to bring damaged ones back into reach.
    pub fn times(&mut self) -> [&mut u64; 3] {
        [
            &mut self.sent_at,
            &mut self.signal_at,
            &mut self.signal_ends,
        ]
    }

    fn status(&self) -> u32 {
        let is_idle = self.sent_at == NEVER;
        u32::from(!self.has_waiting)
            | u32::from(self.received_count > 0) << 1
            | u32::from(is_idle && !self.has_waiting) << 2
            | u32::from(self.signal_ends != NEVER) << 7
            | u32::from(self.has_interrupt) << 9
    }
}

impl Console {
    pub(crate) fn read_serial(&mut self, address: u32, bytes: u32) -> u32 {
        let serial = &mut self.serial;
        if address & 0x10 != 0 {
            return match address & 0xE {
                0..4 => 0xFFFF_FFFF,
                4..8 => 5,
                8 => u32::from(serial.back[0]) | u32::from(serial.back[1]) << 16,
                0xA => serial.back[1].into(),
                0xE => serial.back[2].into(),
                _ => 0,
            };
        }
        match address & 0xE {
            0..4 => {
                let value = u32::from_le_bytes([
                    serial.received[0],
                    serial.received[1],
                    serial.received[2],
                    serial.received[3],
                ]);
                let taken = if bytes == 4 { 4 } else { 1 };
                if serial.received_count > 0 {
                    let last = serial.received[7];
                    serial.received.rotate_left(taken);
                    serial.received[8 - taken..].fill(last);
                    serial.received_count = serial.received_count.saturating_sub(taken as u8);
                }
                value
            }
            4 => serial.status(),
            8 => u32::from(serial.mode) | u32::from(serial.control) << 16,
            0xA => serial.control.into(),
            0xE => serial.speed.into(),
            _ => 0,
        }
    }

    pub(crate) fn write_serial(&mut self, address: u32, value: u32, bytes: u32, now: u64) {
        let serial = &mut self.serial;
        if address & 0x10 != 0 {
            match address & 0xE {
                8 => serial.back[0] = value as u16,
                0xA => serial.back[1] = value as u16 & !0x50,
                0xE => serial.back[2] = value as u16,
                _ => {}
            }
            return;
        }
        match address & 0xE {
            0 => {
                if serial.sent_at == NEVER && serial.control & control::SENDS != 0 {
                    serial.start(value as u8, now);
                } else {
                    serial.waiting = value as u8;
                    serial.has_waiting = true;
                }
            }
            8 => {
                serial.mode = value as u16 & 0x13F;
                if bytes == 4 {
                    self.write_serial_control((value >> 16) as u16, now);
                }
            }
            0xA => self.write_serial_control(value as u16, now),
            0xE => serial.speed = value as u16,
            _ => {}
        }
    }

    fn write_serial_control(&mut self, value: u16, now: u64) {
        let serial = &mut self.serial;
        let changes = serial.control ^ value;
        serial.control = value & !(control::ACKNOWLEDGE | control::RESET);
        if value & control::ACKNOWLEDGE != 0 {
            serial.has_interrupt = false;
        }
        if value & control::RESET != 0 {
            *serial = Serial {
                back: serial.back,
                ..Serial::new()
            };
        }
        if changes & (control::SELECTS | control::SECOND_PORT) != 0
            || serial.control & control::SELECTS == 0
        {
            self.ports.iter_mut().for_each(|port| port.rest());
            serial.signal_at = NEVER;
        }
        if serial.control & control::SENDS != 0 && serial.has_waiting && serial.sent_at == NEVER {
            serial.has_waiting = false;
            serial.start(serial.waiting, now);
        }
    }

    fn raise_serial(&mut self) {
        if !self.serial.has_interrupt {
            self.serial.has_interrupt = true;
            self.interrupts.request(line::PAD);
        }
    }

    pub(crate) fn run_serial(&mut self, now: u64) {
        let serial = &mut self.serial;
        if serial.signal_ends <= now {
            serial.signal_ends = NEVER;
        }
        if serial.signal_at <= now {
            serial.signal_at = NEVER;
            serial.signal_ends = now + SIGNAL_TIME;
            if serial.control & control::INTERRUPT_ON_SIGNAL != 0 {
                self.raise_serial();
            }
        }
        let serial = &mut self.serial;
        if serial.sent_at <= now {
            serial.sent_at = NEVER;
            let answer = if serial.control & control::SELECTS != 0 {
                let port = &mut self.ports[serial.port()];
                let time = if port.is_slow() {
                    SLOW_ANSWER_TIME
                } else {
                    ANSWER_TIME
                };
                let (answer, goes_on) = port.exchange(serial.sending);
                if goes_on {
                    serial.signal_at = now + time;
                }
                answer
            } else {
                0xFF
            };
            serial.receive(answer);
            if serial.has_waiting {
                serial.has_waiting = false;
                serial.start(serial.waiting, now);
            }
            let wanted = 1 << (serial.control >> 8 & 3);
            let by_byte = serial.control & control::INTERRUPT_AFTER_BYTE != 0
                && serial.received_count >= wanted;
            if by_byte || serial.control & control::INTERRUPT_AFTER_SENDING != 0 {
                self.raise_serial();
            }
        }
    }
}

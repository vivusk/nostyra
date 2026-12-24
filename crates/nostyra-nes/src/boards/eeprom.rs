//! 24C01 and 24C02: 128 or 256 bytes behind two wires (I2C).

use nostyra_core_kit::state_fields;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Phase {
    Idle,
    /// The chip's own number and the direction (24C02), or address and direction (24C01).
    Select,
    Address,
    Write,
    Read,
}

pub struct Eeprom {
    pub data: Box<[u8]>,
    clock: bool,
    line: bool,
    phase: u8,
    /// Bits so far of the byte on the wire, and the bits themselves.
    count: u8,
    shift: u8,
    address: u8,
    out: bool,
    /// The ninth bit is the chip's answer and not the reader's.
    answering: bool,
}

state_fields!(Eeprom: clock, line, phase, count, shift, address, out, answering);

impl Eeprom {
    pub fn new(size: usize) -> Self {
        Self {
            data: vec![0; size].into_boxed_slice(),
            clock: false,
            line: false,
            phase: Phase::Idle as u8,
            count: 0,
            shift: 0,
            address: 0,
            out: true,
            answering: false,
        }
    }

    /// What the chip puts on the data line.
    pub fn read(&self) -> bool {
        self.out
    }

    fn enter(&mut self, phase: Phase) {
        self.phase = phase as u8;
        self.count = 0;
        self.shift = 0;
    }

    fn byte(&mut self) -> &mut u8 {
        let at = usize::from(self.address) % self.data.len();
        &mut self.data[at]
    }

    pub fn write(&mut self, clock: bool, line: bool) {
        let (clock_was, line_was) = (self.clock, self.line);
        (self.clock, self.line) = (clock, line);
        if clock_was && clock && line_was != line {
            // The data line only moves like this to start and to stop.
            self.out = true;
            self.answering = false;
            self.enter(if line { Phase::Idle } else { Phase::Select });
        } else if !clock_was && clock {
            self.clock_up(line);
        } else if clock_was && !clock {
            self.clock_down();
        }
    }

    fn clock_up(&mut self, line: bool) {
        const READ: u8 = Phase::Read as u8;
        match self.phase {
            // After eight bits out the reader says with a 0 that it wants more.
            READ if self.count == 8 && line && !self.answering => self.enter(Phase::Idle),
            READ => {}
            _ if self.count < 8 => self.shift = self.shift << 1 | u8::from(line),
            _ => {}
        }
        // Nobody has to stop the clock when nothing goes on.
        self.count = self.count.saturating_add(1);
    }

    fn clock_down(&mut self) {
        const IDLE: u8 = Phase::Idle as u8;
        const READ: u8 = Phase::Read as u8;
        self.answering &= self.count < 9;
        match (self.phase, self.count) {
            (IDLE, _) | (_, 0) => self.out = true,
            (READ, 9) => {
                self.count = 0;
                self.address = self.address.wrapping_add(1);
                self.send();
            }
            (READ, 8) => self.out = true,
            (READ, _) => self.send(),
            (_, 8) => self.byte_arrived(),
            (_, 9) => {
                self.count = 0;
                self.shift = 0;
                self.out = true;
            }
            _ => {}
        }
    }

    fn send(&mut self) {
        let bit = 7 - self.count.min(7);
        self.out = *self.byte() >> bit & 1 != 0;
    }

    /// Eight bits are in: use them and answer with a 0 for the ninth.
    fn byte_arrived(&mut self) {
        const SELECT: u8 = Phase::Select as u8;
        const ADDRESS: u8 = Phase::Address as u8;
        let value = self.shift;
        let small = self.data.len() == 128;
        let next = match self.phase {
            SELECT if small => {
                self.address = value >> 1;
                if value & 1 != 0 {
                    Phase::Read
                } else {
                    Phase::Write
                }
            }
            SELECT if value & 0xF0 != 0xA0 => Phase::Idle,
            SELECT if value & 1 != 0 => Phase::Read,
            SELECT => Phase::Address,
            ADDRESS => {
                self.address = value;
                Phase::Write
            }
            _ => {
                *self.byte() = value;
                // Writing stays within a page.
                let page = if small { 3 } else { 7 };
                self.address = self.address & !page | self.address.wrapping_add(1) & page;
                Phase::Write
            }
        };
        self.answering = next != Phase::Idle;
        self.out = !self.answering;
        self.phase = next as u8;
        if next == Phase::Read {
            // The address moves on after every byte; the first one is still to come.
            self.address = self.address.wrapping_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(chip: &mut Eeprom, byte: u8) {
        for bit in (0..8).rev() {
            let line = byte >> bit & 1 != 0;
            chip.write(false, line);
            chip.write(true, line);
        }
        chip.write(false, true);
        assert!(!chip.read(), "acknowledged");
        chip.write(true, true);
        chip.write(false, true);
    }

    fn receive(chip: &mut Eeprom, more: bool) -> u8 {
        let byte = (0..8).fold(0, |byte, _| {
            chip.write(true, true);
            let bit = u8::from(chip.read());
            chip.write(false, true);
            byte << 1 | bit
        });
        chip.write(false, !more);
        chip.write(true, !more);
        chip.write(false, !more);
        byte
    }

    fn start(chip: &mut Eeprom) {
        chip.write(false, true);
        chip.write(true, true);
        chip.write(true, false);
        chip.write(false, false);
    }

    fn stop(chip: &mut Eeprom) {
        chip.write(false, false);
        chip.write(true, false);
        chip.write(true, true);
    }

    #[test]
    fn keeps_what_was_written() {
        for (size, write, read) in [
            (256, &[0xA0, 0x21][..], &[0xA0, 0x21][..]),
            (128, &[0x42], &[]),
        ] {
            let mut chip = Eeprom::new(size);
            start(&mut chip);
            write.iter().for_each(|&byte| send(&mut chip, byte));
            send(&mut chip, 0x5A);
            send(&mut chip, 0xC3);
            stop(&mut chip);
            assert_eq!(chip.data[0x21..0x23], [0x5A, 0xC3]);
            if !read.is_empty() {
                start(&mut chip);
                read.iter().for_each(|&byte| send(&mut chip, byte));
            }
            start(&mut chip);
            send(&mut chip, if size == 256 { 0xA1 } else { 0x43 });
            assert_eq!(receive(&mut chip, true), 0x5A);
            assert_eq!(receive(&mut chip, false), 0xC3);
            stop(&mut chip);
        }
    }
}

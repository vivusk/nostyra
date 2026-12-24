//! The serial EEPROM (93C46 and its larger relatives) on homebrew cartridges. Its select
//! line is the cartridge counter's bit 7, the clock is bit 1, and data goes both ways over
//! AUDIN.

use nostyra_core_kit::state_fields;

pub const LARGEST: usize = 2048;

const SELECT: u16 = 1 << 7;
const CLOCK: u16 = 1 << 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    size: usize,
    /// Of the address in a command, which can be more than the chip needs.
    address_bits: u32,
    data_bits: u32,
}

impl Kind {
    /// By the header's byte 60: 0 for none, `None` if there is no such chip.
    pub fn of_header(value: u8) -> Option<Option<Self>> {
        const IN_BYTES: u8 = 0x80;
        let (size, address_bits) = match value & 0x0F {
            0 => return Some(None),
            1 => (128, 6),
            2 => (256, 8),
            3 => (512, 8),
            4 => (1024, 10),
            5 => (2048, 10),
            _ => return None,
        };
        let in_bytes = value & IN_BYTES != 0;
        Some(Some(Self {
            size,
            address_bits: address_bits + u32::from(in_bytes),
            data_bits: if in_bytes { 8 } else { 16 },
        }))
    }
}

/// What the chip is waiting for.
const START: u8 = 0;
const COMMAND: u8 = 1;
const DATA: u8 = 2;
const READING: u8 = 3;
/// The command is complete; writing begins when the select line falls.
const READY: u8 = 4;

pub struct Eeprom {
    kind: Kind,
    pub cells: Vec<u8>,
    selected: bool,
    clock: bool,
    phase: u8,
    /// Bits as they come in, or what still has to go out, and how many.
    bits: u32,
    count: u8,
    command: u16,
    writable: bool,
    /// The chip's data line.
    pub output: bool,
}

state_fields!(Eeprom: selected, clock, phase, bits, count, command, writable, output);

impl Eeprom {
    pub fn new(kind: Kind) -> Self {
        Self::with_cells(kind, vec![0xFF; kind.size])
    }

    /// Switched off and on again: nothing but the cells stays, and they do not move.
    pub fn restarted(self) -> Self {
        Self::with_cells(self.kind, self.cells)
    }

    fn with_cells(kind: Kind, cells: Vec<u8>) -> Self {
        Self {
            kind,
            cells,
            selected: false,
            clock: false,
            phase: START,
            bits: 0,
            count: 0,
            command: 0,
            writable: false,
            output: true,
        }
    }

    /// The counts can still be too high for what the chip waits for; then it waits no longer.
    pub fn repair(&mut self) {
        self.phase = self.phase.min(READY);
        self.count = self.count.min(31);
    }

    /// The lines as the cartridge's counter and AUDIN have them now.
    pub fn set_lines(&mut self, counter: u16, data: bool) {
        let (selected, clock) = (counter & SELECT != 0, counter & CLOCK != 0);
        if self.selected && !selected {
            if self.phase == READY {
                self.write();
            }
            self.phase = START;
            self.count = 0;
            self.output = true;
        }
        let rises = clock && !self.clock;
        self.selected = selected;
        self.clock = clock;
        if selected && rises {
            self.clock_in(data);
        }
    }

    fn clock_in(&mut self, data: bool) {
        let kind = self.kind;
        match self.phase {
            START if data => {
                self.phase = COMMAND;
                self.bits = 0;
                self.count = 0;
            }
            COMMAND => {
                self.take(data);
                if u32::from(self.count) >= 2 + kind.address_bits {
                    self.command = self.bits as u16;
                    self.bits = 0;
                    self.count = 0;
                    self.begin();
                }
            }
            DATA => {
                self.take(data);
                if u32::from(self.count) >= kind.data_bits {
                    self.phase = READY;
                }
            }
            READING => {
                if self.count == 0 {
                    // Goes on with the next cell for as long as it is clocked.
                    let next = self.address() + 1;
                    self.command =
                        self.command & !self.address_mask() | next as u16 & self.address_mask();
                    self.fetch();
                }
                self.count -= 1;
                self.output = self.bits >> self.count & 1 != 0;
            }
            _ => {}
        }
    }

    fn take(&mut self, data: bool) {
        self.bits = self.bits << 1 | u32::from(data);
        self.count += 1;
    }

    fn address_mask(&self) -> u16 {
        (1 << self.kind.address_bits) - 1
    }

    fn address(&self) -> usize {
        usize::from(self.command & self.address_mask())
    }

    fn operation(&self) -> u16 {
        self.command >> self.kind.address_bits & 3
    }

    /// For operation 0 the upper two address bits tell what to do.
    fn special(&self) -> u16 {
        self.command >> (self.kind.address_bits - 2) & 3
    }

    fn begin(&mut self) {
        self.phase = match (self.operation(), self.special()) {
            (1, _) | (0, 1) => DATA,
            (2, _) => {
                self.fetch();
                // A zero comes before the first bit.
                self.output = false;
                READING
            }
            (0, special @ (0 | 3)) => {
                self.writable = special == 3;
                READY
            }
            _ => READY,
        };
    }

    /// Where the cell is: words start with their low byte.
    fn cell(&self, address: usize) -> usize {
        let bytes = self.kind.data_bits as usize / 8;
        (address * bytes) & (self.kind.size - 1)
    }

    fn fetch(&mut self) {
        let at = self.cell(self.address());
        self.bits = self.cells[at].into();
        if self.kind.data_bits == 16 {
            self.bits |= u32::from(self.cells[at + 1]) << 8;
        }
        self.count = self.kind.data_bits as u8;
    }

    fn write(&mut self) {
        if !self.writable {
            return;
        }
        let bytes = (self.bits as u16).to_le_bytes();
        let wide = self.kind.data_bits == 16;
        let value = |byte: usize, erase: bool| {
            if erase {
                0xFF
            } else {
                bytes[byte & usize::from(wide)]
            }
        };
        match (self.operation(), self.special()) {
            (operation @ (1 | 3), _) => {
                let at = self.cell(self.address());
                for byte in 0..self.kind.data_bits as usize / 8 {
                    self.cells[at + byte] = value(byte, operation == 3);
                }
            }
            (0, special @ (1 | 2)) => {
                for (at, cell) in self.cells.iter_mut().enumerate() {
                    *cell = value(at, special == 2);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(chip: &mut Eeprom, bits: u32, count: u32) {
        for bit in (0..count).rev() {
            let data = bits >> bit & 1 != 0;
            chip.set_lines(SELECT, data);
            chip.set_lines(SELECT | CLOCK, data);
        }
    }

    fn end(chip: &mut Eeprom) {
        chip.set_lines(SELECT, false);
        chip.set_lines(0, false);
    }

    fn read(chip: &mut Eeprom, count: u32) -> u32 {
        (0..count).fold(0, |bits, _| {
            chip.set_lines(SELECT, false);
            chip.set_lines(SELECT | CLOCK, false);
            bits << 1 | u32::from(chip.output)
        })
    }

    fn chip(header: u8) -> Eeprom {
        Eeprom::new(Kind::of_header(header).flatten().expect("a known chip"))
    }

    #[test]
    fn words_are_kept_with_the_low_byte_first() {
        let mut chip = chip(1);
        // Not before writing was allowed.
        send(&mut chip, 0b101 << 22 | 1 << 16 | 0x1234, 25);
        end(&mut chip);
        assert_eq!(chip.cells[2..4], [0xFF, 0xFF]);
        send(&mut chip, 0b100 << 6 | 0b11 << 4, 9);
        end(&mut chip);
        send(&mut chip, 0b101 << 22 | 1 << 16 | 0x1234, 25);
        end(&mut chip);
        assert_eq!(chip.cells[..5], [0xFF, 0xFF, 0x34, 0x12, 0xFF]);
        send(&mut chip, 0b110 << 6 | 1, 9);
        assert!(!chip.output);
        assert_eq!(read(&mut chip, 32), 0x1234_FFFF);
        end(&mut chip);
        send(&mut chip, 0b111 << 6 | 1, 9);
        end(&mut chip);
        assert!(chip.cells.iter().all(|&cell| cell == 0xFF));
    }

    #[test]
    fn byte_chips_have_one_more_address_bit() {
        let mut chip = chip(0x81);
        send(&mut chip, 0b100 << 7 | 0b11 << 5, 10);
        end(&mut chip);
        send(&mut chip, 0b101 << 15 | 3 << 8 | 0x5A, 18);
        end(&mut chip);
        assert_eq!(chip.cells[2..5], [0xFF, 0x5A, 0xFF]);
        send(&mut chip, 0b110 << 7 | 3, 10);
        assert_eq!(read(&mut chip, 8), 0x5A);
    }

    #[test]
    fn a_damaged_count_comes_to_an_end() {
        for header in [1, 0x81, 5, 0x85] {
            for phase in [START, COMMAND, DATA, READING, READY] {
                let mut chip = chip(header);
                (chip.phase, chip.count) = (phase, u8::MAX);
                chip.repair();
                send(&mut chip, u32::MAX, 32);
                for _ in 0..10 {
                    read(&mut chip, 32);
                }
                end(&mut chip);
                let bits = 2 + chip.kind.address_bits;
                send(&mut chip, 0b110 << (bits - 2), 1 + bits);
                let erased = (1 << chip.kind.data_bits) - 1;
                let data_bits = chip.kind.data_bits;
                assert_eq!(read(&mut chip, data_bits), erased, "{header}, {phase}");
            }
        }
    }

    #[test]
    fn unknown_chips_are_refused() {
        assert_eq!(Kind::of_header(0), Some(None));
        assert_eq!(Kind::of_header(6), None);
        assert_eq!(Kind::of_header(0x41), Kind::of_header(1));
    }
}

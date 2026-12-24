//! Serial memory chips that keep the save game of some cartridges. The program moves two
//! lines, clock and data, bit by bit.

use nostyra_core_kit::state_fields;

/// Where a board connects the two lines.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Wiring {
    /// Data in bit 0, clock in bit 1.
    Sega,
    /// Electronic Arts: data in bit 7, clock in bit 6.
    Arts,
    /// NBA Jam: written like Sega's, read in bit 1.
    Jam,
    /// Later Acclaim games: data in the odd byte, clock in the even one, and register
    /// A130F1 chooses between it and the ROM.
    Split,
    /// Written at 300000, read in bit 7 from 380000 on.
    Codemasters,
}

/// How a chip is told the address.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// Seven bits and the direction in one byte.
    Tiny,
    /// Upper bits in the byte that calls the chip, then one more byte.
    Small,
    /// Two bytes after the call.
    Large,
}

#[derive(Clone, Copy)]
pub struct Kind {
    pub wiring: Wiring,
    pub protocol: Protocol,
    /// Both powers of two. Bytes written in one go stay within a page.
    pub size: u16,
    pub page: u16,
}

/// What the next byte is.
const IDLE: u8 = 0;
const CALL: u8 = 1;
const ADDRESS_HIGH: u8 = 2;
const ADDRESS_LOW: u8 = 3;
const WRITE: u8 = 4;
const READ: u8 = 5;

/// The chip does not touch the data line.
const FREE: u8 = 2;

pub struct Eeprom {
    pub kind: Kind,
    data: bool,
    clock: bool,
    /// What the chip puts on the data line: 0, 1 or [`FREE`].
    answer: u8,
    stage: u8,
    /// Clocks of the current byte, the ninth confirms it.
    bits: u8,
    shift: u8,
    address: u16,
}

state_fields!(Eeprom: data, clock, answer, stage, bits, shift, address);

impl Eeprom {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            data: true,
            clock: true,
            answer: FREE,
            stage: IDLE,
            bits: 0,
            shift: 0,
            address: 0,
        }
    }

    /// Whether the program writes to the chip at this address, which only counts where the
    /// cartridge is.
    pub fn write(&mut self, address: u32, value: u8, memory: &mut [u8]) {
        let bit = |at: u8| value >> at & 1 != 0;
        let odd = address & 1 != 0;
        let (area, data, clock) = match self.kind.wiring {
            Wiring::Sega | Wiring::Jam => (address >> 20 >= 2 && odd, bit(0), bit(1)),
            Wiring::Arts => (address >> 20 >= 2 && odd, bit(7), bit(6)),
            Wiring::Split if odd => (address >> 16 == 0x20, bit(0), self.clock),
            Wiring::Split => (address >> 16 == 0x20, self.data, bit(0)),
            Wiring::Codemasters => (address >> 19 == 0x30 >> 3, bit(0), bit(1)),
        };
        if area {
            self.move_lines(data, clock, memory);
        }
    }

    /// The byte at an odd address.
    pub fn read(&self) -> u8 {
        let line = match self.answer {
            FREE => u8::from(self.data),
            bit => bit,
        };
        match self.kind.wiring {
            Wiring::Sega | Wiring::Split => line,
            Wiring::Jam => line << 1,
            Wiring::Arts | Wiring::Codemasters => line << 7,
        }
    }

    fn move_lines(&mut self, data: bool, clock: bool, memory: &mut [u8]) {
        let old = (self.data, self.clock);
        (self.data, self.clock) = (data, clock);
        if old.1 && clock {
            // The data line only moves during a clock to start or stop.
            if old.0 != data {
                self.stage = if data { IDLE } else { CALL };
                self.bits = 0;
                self.answer = FREE;
            }
        } else if self.stage == IDLE {
        } else if clock && !old.1 {
            if self.bits < 8 {
                if self.stage != READ {
                    self.shift = self.shift << 1 | u8::from(data);
                }
            } else if self.stage == READ && data && self.answer == FREE {
                // The program does not want more.
                self.stage = IDLE;
            }
            self.bits += 1;
        } else if !clock && old.1 {
            self.clock_fell(memory);
        }
    }

    fn clock_fell(&mut self, memory: &mut [u8]) {
        match self.bits {
            8 if self.stage == READ => self.answer = FREE,
            8 => {
                self.take_byte(memory);
                self.answer = if self.stage == IDLE { FREE } else { 0 };
            }
            9 => {
                self.bits = 0;
                self.answer = FREE;
                if self.stage == READ {
                    self.shift = memory[self.place()];
                    self.address = self.address.wrapping_add(1);
                    self.answer = self.shift >> 7;
                }
            }
            bits if self.stage == READ => self.answer = self.shift >> (7 - bits) & 1,
            _ => {}
        }
    }

    fn place(&self) -> usize {
        usize::from(self.address & (self.kind.size - 1))
    }

    fn take_byte(&mut self, memory: &mut [u8]) {
        let value = u16::from(self.shift);
        let (reads, protocol) = (value & 1 != 0, self.kind.protocol);
        self.stage = match self.stage {
            CALL if protocol == Protocol::Tiny => {
                self.address = value >> 1;
                if reads {
                    READ
                } else {
                    WRITE
                }
            }
            // Other chips have other names.
            CALL if value >> 4 != 0xA => IDLE,
            CALL => {
                if protocol == Protocol::Small {
                    self.address = (value >> 1 & 7) << 8 | self.address & 0xFF;
                }
                match (reads, protocol) {
                    (true, _) => READ,
                    (false, Protocol::Large) => ADDRESS_HIGH,
                    (false, _) => ADDRESS_LOW,
                }
            }
            ADDRESS_HIGH => {
                self.address = value << 8;
                ADDRESS_LOW
            }
            ADDRESS_LOW => {
                self.address = self.address & 0xFF00 | value;
                WRITE
            }
            _ => {
                memory[self.place()] = self.shift;
                let within = self.kind.page - 1;
                self.address = self.address & !within | (self.address + 1) & within;
                WRITE
            }
        };
    }

    /// Repairs values from a damaged state.
    pub fn limit(&mut self) {
        // The ninth clock ends with the byte.
        self.bits = self.bits.min(if self.clock { 9 } else { 8 });
        self.stage = self.stage.min(READ);
        self.answer = self.answer.min(FREE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [(Wiring, u32); 5] = [
        (Wiring::Sega, 0x20_0001),
        (Wiring::Arts, 0x20_0001),
        (Wiring::Jam, 0x20_0001),
        (Wiring::Split, 0x20_0001),
        (Wiring::Codemasters, 0x30_0001),
    ];

    struct Program {
        chip: Eeprom,
        memory: Vec<u8>,
        address: u32,
    }

    impl Program {
        fn new(wiring: Wiring, address: u32, protocol: Protocol, size: u16, page: u16) -> Self {
            let chip = Eeprom::new(Kind {
                wiring,
                protocol,
                size,
                page,
            });
            Self {
                chip,
                memory: vec![0xFF; usize::from(size)],
                address,
            }
        }

        fn lines(&mut self, data: u8, clock: u8) {
            let value = match self.chip.kind.wiring {
                Wiring::Arts => data << 7 | clock << 6,
                Wiring::Split => {
                    let even = self.address & !1;
                    self.chip.write(even, clock, &mut self.memory);
                    data
                }
                _ => data | clock << 1,
            };
            self.chip.write(self.address, value, &mut self.memory);
        }

        fn start(&mut self) {
            for (data, clock) in [(1, 0), (1, 1), (0, 1), (0, 0)] {
                self.lines(data, clock);
            }
        }

        fn stop(&mut self) {
            for (data, clock) in [(0, 0), (0, 1), (1, 1)] {
                self.lines(data, clock);
            }
        }

        /// Returns whether the chip confirmed the byte.
        fn send(&mut self, value: u8) -> bool {
            for bit in (0..8).rev() {
                let bit = value >> bit & 1;
                self.lines(bit, 0);
                self.lines(bit, 1);
                self.lines(bit, 0);
            }
            self.lines(1, 0);
            self.lines(1, 1);
            let confirmed = self.chip.read() == 0;
            self.lines(1, 0);
            confirmed
        }

        fn receive(&mut self, more: bool) -> u8 {
            let mut value = 0;
            for _ in 0..8 {
                self.lines(1, 1);
                value = value << 1 | u8::from(self.chip.read() != 0);
                self.lines(1, 0);
            }
            let end = u8::from(!more);
            // The data line may only change while the clock is low.
            for (data, clock) in [(end, 0), (end, 1), (end, 0), (1, 0)] {
                self.lines(data, clock);
            }
            value
        }
    }

    #[test]
    fn what_was_written_is_read_back_over_every_wiring() {
        for (wiring, address) in ALL {
            let mut program = Program::new(wiring, address, Protocol::Small, 0x400, 16);
            program.start();
            // Within the third of four parts, over the end of a page.
            assert!(program.send(0xA4) && program.send(0x1E));
            assert!([1, 2, 3].into_iter().all(|byte| program.send(byte)));
            program.stop();
            assert_eq!(program.memory[0x21E..0x220], [1, 2]);
            assert_eq!(program.memory[0x210], 3);

            program.start();
            assert!(program.send(0xA4) && program.send(0x1E));
            program.start();
            assert!(program.send(0xA5));
            assert_eq!([program.receive(true), program.receive(false)], [1, 2]);
            program.stop();
        }
    }

    #[test]
    fn small_and_large_chips_take_their_own_addresses() {
        let mut program = Program::new(Wiring::Sega, 0x20_0001, Protocol::Tiny, 0x80, 4);
        program.start();
        assert!(program.send(0x45 << 1) && program.send(0x77));
        program.stop();
        assert_eq!(program.memory[0x45], 0x77);

        let mut program = Program::new(Wiring::Split, 0x20_0001, Protocol::Large, 0x2000, 64);
        program.start();
        assert!(!program.send(0x50));
        program.start();
        assert!([0xA0, 0x12, 0x34, 0x99]
            .into_iter()
            .all(|b| program.send(b)));
        program.stop();
        assert_eq!(program.memory[0x1234], 0x99);
    }

    #[test]
    fn damaged_states_do_no_harm() {
        let mut program = Program::new(Wiring::Sega, 0x20_0001, Protocol::Small, 0x400, 16);
        for stage in 0..=0xFF {
            for (bits, clock) in [
                (8, false),
                (9, false),
                (0xFF, false),
                (9, true),
                (0xFF, true),
            ] {
                let chip = &mut program.chip;
                (chip.stage, chip.bits, chip.clock) = (stage, bits, clock);
                chip.answer = 0;
                chip.limit();
                program.receive(true);
            }
        }
    }
}

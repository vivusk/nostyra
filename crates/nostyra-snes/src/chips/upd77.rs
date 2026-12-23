//! NEC µPD77C25 and µPD96050: the signal processors behind the DSP and ST01x chips, for the
//! programs that have to come from the user's own firmware file.

use crate::state_codec::{state_fields, StateCodec, StateItem};

/// Status register bits.
const RQM: u16 = 0x8000;
const DRS: u16 = 0x1000;
const DRC: u16 = 0x0400;
/// Bits the program cannot write.
const SR_FIXED: u16 = 0x907C;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    Upd77c25,
    Upd96050,
}

impl Model {
    pub const fn program_words(self) -> usize {
        match self {
            Self::Upd77c25 => 0x800,
            Self::Upd96050 => 0x4000,
        }
    }

    #[cfg(test)]
    pub const fn data_words(self) -> usize {
        match self {
            Self::Upd77c25 => 0x400,
            Self::Upd96050 => 0x800,
        }
    }

    pub const fn ram_words(self) -> usize {
        match self {
            Self::Upd77c25 => 0x100,
            Self::Upd96050 => 0x800,
        }
    }

    /// Program (three bytes per word) followed by data (two bytes per word).
    #[cfg(test)]
    pub const fn firmware_size(self) -> usize {
        self.program_words() * 3 + self.data_words() * 2
    }

    const fn stack_mask(self) -> u8 {
        match self {
            Self::Upd77c25 => 3,
            Self::Upd96050 => 7,
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Flags {
    zero: bool,
    carry: bool,
    sign: [bool; 2],
    overflow: [bool; 2],
}

state_fields!(Flags: zero, carry, sign, overflow);

pub struct Upd77 {
    model: Model,
    program: Vec<u32>,
    data: Vec<u16>,
    pc: u16,
    stack: [u16; 8],
    sp: u8,
    /// Data RAM and data ROM pointers.
    dp: u16,
    rp: u16,
    k: i16,
    l: i16,
    accumulators: [u16; 2],
    flags: [Flags; 2],
    temporary: [u16; 2],
    /// The data and status registers that the SNES sees.
    dr: u16,
    sr: u16,
    serial: [u16; 2],
    budget: i32,
}

state_fields!(Upd77: pc, stack, sp, dp, rp, k, l, accumulators, flags, temporary, dr, sr, serial,
    budget);

impl Upd77 {
    /// `firmware` must have the model's size.
    pub fn new(model: Model, firmware: &[u8]) -> Self {
        let (program, data) = firmware.split_at(model.program_words() * 3);
        Self {
            model,
            program: program
                .as_chunks::<3>()
                .0
                .iter()
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], 0]))
                .collect(),
            data: data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect(),
            pc: 0,
            stack: [0; 8],
            sp: 0,
            dp: 0,
            rp: 0,
            k: 0,
            l: 0,
            accumulators: [0; 2],
            flags: [Flags::default(); 2],
            temporary: [0; 2],
            dr: 0,
            sr: 0,
            serial: [0; 2],
            budget: 0,
        }
    }

    pub fn reset(&mut self) {
        (self.pc, self.sp, self.sr, self.budget) = (0, 0, 0, 0);
        self.flags = [Flags::default(); 2];
        self.rp = self.data.len() as u16 - 1;
    }

    pub fn sync_state(&mut self, codec: &mut StateCodec<'_>) {
        self.sync(codec);
        self.sp &= self.model.stack_mask();
    }

    /// Runs for a number of the chip's clocks, one instruction each.
    pub fn run_for(&mut self, ram: &mut [u8], clocks: i32) {
        self.budget += clocks;
        while self.budget > 0 {
            self.budget -= 1;
            let at = self.pc;
            self.step(ram);
            if self.pc == at {
                // Waiting for the SNES in a jump to itself.
                self.budget = 0;
            }
        }
    }

    pub fn read_status(&self) -> u8 {
        (self.sr >> 8) as u8
    }

    pub fn read_data(&mut self) -> u8 {
        let high = self.sr & DRS != 0;
        self.data_accessed();
        (self.dr >> if high { 8 } else { 0 }) as u8
    }

    pub fn write_data(&mut self, value: u8) {
        self.dr = if self.sr & DRS != 0 {
            self.dr & 0x00FF | u16::from(value) << 8
        } else {
            self.dr & 0xFF00 | u16::from(value)
        };
        self.data_accessed();
    }

    /// A 16-bit transfer takes two accesses; the last one ends the request.
    fn data_accessed(&mut self) {
        if self.sr & DRC == 0 {
            self.sr ^= DRS;
            if self.sr & DRS != 0 {
                return;
            }
        }
        self.sr &= !RQM;
    }

    fn step(&mut self, ram: &mut [u8]) {
        let mask = self.program.len() as u16 - 1;
        let opcode = self.program[usize::from(self.pc & mask)];
        self.pc = (self.pc + 1) & mask;
        match opcode >> 22 {
            0 => self.operate(opcode, ram),
            1 => {
                self.operate(opcode, ram);
                self.sp = self.sp.wrapping_sub(1) & self.model.stack_mask();
                self.pc = self.stack[usize::from(self.sp)];
            }
            2 => self.jump(opcode),
            _ => self.store(opcode as u8 & 15, (opcode >> 6) as u16, ram),
        }
    }

    /// The product register's high and low word.
    fn product(&self) -> (u16, u16) {
        let product = i32::from(self.k) * i32::from(self.l);
        ((product >> 15) as u16, (product << 1) as u16)
    }

    fn ram_offset(&self, at: u16) -> usize {
        usize::from(at) % self.model.ram_words() * 2
    }

    fn read_ram(&self, ram: &[u8], at: u16) -> u16 {
        let at = self.ram_offset(at);
        u16::from_le_bytes([ram[at], ram[at + 1]])
    }

    fn read_table(&self) -> u16 {
        self.data[usize::from(self.rp) % self.data.len()]
    }

    fn operate(&mut self, opcode: u32, ram: &mut [u8]) {
        let bus = self.load((opcode >> 4 & 15) as u8, ram);
        if opcode >> 16 & 15 != 0 {
            let operand = match opcode >> 20 & 3 {
                0 => self.read_ram(ram, self.dp),
                1 => bus,
                2 => self.product().0,
                _ => self.product().1,
            };
            self.calculate(
                (opcode >> 16 & 15) as u8,
                (opcode >> 15 & 1) as usize,
                operand,
            );
        }
        let target = opcode as u8 & 15;
        self.store(target, bus, ram);
        if target != 4 {
            let low = match opcode >> 13 & 3 {
                1 => self.dp + 1,
                2 => self.dp.wrapping_sub(1),
                3 => 0,
                _ => self.dp,
            };
            self.dp = self.dp & !15 | low & 15;
            self.dp ^= (opcode >> 5 & 0xF0) as u16;
        }
        if target != 5 && opcode & 0x100 != 0 {
            self.rp = self.rp.wrapping_sub(1) % self.data.len() as u16;
        }
    }

    fn load(&mut self, source: u8, ram: &[u8]) -> u16 {
        match source {
            0 => self.temporary[1],
            1 => self.accumulators[0],
            2 => self.accumulators[1],
            3 => self.temporary[0],
            4 => self.dp,
            5 => self.rp,
            6 => self.read_table(),
            // The saturated value for an overflow of accumulator A.
            7 => 0x8000 - u16::from(self.flags[0].sign[1]),
            8 => {
                self.sr |= RQM;
                self.dr
            }
            9 => self.dr,
            10 => self.sr,
            11 | 12 => self.serial[0],
            13 => self.k as u16,
            14 => self.l as u16,
            _ => self.read_ram(ram, self.dp),
        }
    }

    fn store(&mut self, target: u8, value: u16, ram: &mut [u8]) {
        match target {
            1 => self.accumulators[0] = value,
            2 => self.accumulators[1] = value,
            3 => self.temporary[0] = value,
            4 => self.dp = value % self.model.ram_words() as u16,
            5 => self.rp = value % self.data.len() as u16,
            6 => {
                self.dr = value;
                self.sr |= RQM;
            }
            7 => self.sr = self.sr & SR_FIXED | value & !SR_FIXED,
            8 | 9 => self.serial[1] = value,
            10 => self.k = value as i16,
            11 => (self.k, self.l) = (value as i16, self.read_table() as i16),
            12 => {
                self.l = value as i16;
                self.k = self.read_ram(ram, self.dp | 0x40) as i16;
            }
            13 => self.l = value as i16,
            14 => self.temporary[1] = value,
            15 => {
                let at = self.ram_offset(self.dp);
                ram[at..at + 2].copy_from_slice(&value.to_le_bytes());
            }
            _ => {}
        }
    }

    fn calculate(&mut self, operation: u8, which: usize, operand: u16) {
        // Carries come in from the other accumulator's flag.
        let carry_in = u16::from(self.flags[which ^ 1].carry);
        let old = self.accumulators[which];
        let sum = |value: u16, carry: u16| {
            let (partial, first) = old.overflowing_add(value);
            let (result, second) = partial.overflowing_add(carry);
            let overflow = !(old ^ value) & (old ^ result) & 0x8000 != 0;
            (result, first | second, overflow)
        };
        let difference = |value: u16, borrow: u16| {
            let (partial, first) = old.overflowing_sub(value);
            let (result, second) = partial.overflowing_sub(borrow);
            let overflow = (old ^ value) & (old ^ result) & 0x8000 != 0;
            (result, first | second, overflow)
        };
        let (result, carry, overflow) = match operation {
            1 => (old | operand, false, false),
            2 => (old & operand, false, false),
            3 => (old ^ operand, false, false),
            4 => difference(operand, 0),
            5 => sum(operand, 0),
            6 => difference(operand, carry_in),
            7 => sum(operand, carry_in),
            8 => difference(1, 0),
            9 => sum(1, 0),
            10 => (!old, false, false),
            11 => (old >> 1 | old & 0x8000, old & 1 != 0, false),
            12 => (old << 1 | carry_in, old & 0x8000 != 0, false),
            13 => (old << 2 | 3, false, false),
            14 => (old << 4 | 15, false, false),
            _ => (old.swap_bytes(), false, false),
        };
        self.accumulators[which] = result;
        let flags = &mut self.flags[which];
        (flags.zero, flags.carry) = (result == 0, carry);
        flags.sign[0] = result & 0x8000 != 0;
        flags.overflow[0] = overflow;
        if !(4..=9).contains(&operation) {
            flags.overflow[1] = false;
        } else if overflow {
            // Two overflows in opposite directions cancel out.
            flags.overflow[1] = !flags.overflow[1] || flags.sign[0] == flags.sign[1];
        }
        if !flags.overflow[1] {
            flags.sign[1] = flags.sign[0];
        } else if overflow {
            flags.sign[1] = !flags.sign[0];
        }
    }

    fn jump(&mut self, opcode: u32) {
        let near = (opcode >> 2 & 0x7FF) as u16 | ((opcode & 3) << 11) as u16;
        let target = self.pc & 0x2000 | near;
        let code = opcode >> 13 & 0x1FF;
        let [a, b] = self.flags;
        let low = self.dp & 15;
        let taken = match code {
            0x000 => {
                self.pc = self.serial[1];
                return;
            }
            // Even pairs of codes test a flag for 0 and for 1.
            0x080..=0x0AF => {
                let flag = match code >> 2 & 15 {
                    0 => a.carry,
                    1 => b.carry,
                    2 => a.zero,
                    3 => b.zero,
                    4 => a.overflow[0],
                    5 => b.overflow[0],
                    6 => a.overflow[1],
                    7 => b.overflow[1],
                    8 => a.sign[0],
                    9 => b.sign[0],
                    10 => a.sign[1],
                    _ => b.sign[1],
                };
                flag == (code & 2 != 0)
            }
            0x0B0 => low == 0,
            0x0B1 => low != 0,
            0x0B2 => low == 15,
            0x0B3 => low != 15,
            // The serial port is not connected.
            0x0B4 | 0x0B8 => true,
            0x0BC => self.sr & RQM == 0,
            0x0BE => self.sr & RQM != 0,
            0x100 | 0x101 | 0x140 | 0x141 => {
                if code & 0x40 != 0 {
                    self.stack[usize::from(self.sp)] = self.pc;
                    self.sp = (self.sp + 1) & self.model.stack_mask();
                }
                self.pc = near | if code & 1 != 0 { 0x2000 } else { 0 };
                return;
            }
            _ => false,
        };
        if taken {
            self.pc = target;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LD: u32 = 3 << 22;
    const JP: u32 = 2 << 22;

    fn load(value: u16, target: u32) -> u32 {
        LD | u32::from(value) << 6 | target
    }

    fn chip(program: &[u32]) -> Upd77 {
        let mut firmware = vec![0; Model::Upd77c25.firmware_size()];
        for (word, bytes) in program.iter().zip(firmware.as_chunks_mut::<3>().0) {
            bytes.copy_from_slice(&word.to_le_bytes()[..3]);
        }
        let mut chip = Upd77::new(Model::Upd77c25, &firmware);
        chip.reset();
        chip
    }

    /// Echoes the product of two words the way the DSP programs talk to the SNES.
    #[test]
    fn multiplies_words_from_the_data_register() {
        let wait = |at: u32| JP | 0x0BE << 13 | at << 2;
        let program = [
            load(0, 7),  // 16-bit transfers
            8 << 4,      // request a word
            wait(2),     // until the SNES has written it
            9 << 4 | 10, // K = DR
            8 << 4,      // request another
            wait(5),
            9 << 4 | 13,               // L = DR
            2 << 20 | 1 << 16,         // A |= M
            1 << 4 | 6,                // DR = A
            JP | 0x100 << 13 | 9 << 2, // stop
        ];
        let (mut chip, mut ram) = (chip(&program), [0; 512]);
        for word in [0x4000u16, 0x2000] {
            chip.run_for(&mut ram, 100);
            assert_eq!(chip.read_status() & 0x80, 0x80, "asks for a word");
            for byte in word.to_le_bytes() {
                chip.write_data(byte);
            }
            assert_eq!(chip.read_status() & 0x80, 0);
        }
        chip.run_for(&mut ram, 100);
        assert_eq!([chip.read_data(), chip.read_data()], [0x00, 0x10]);
    }

    #[test]
    fn tracks_overflow_across_two_additions() {
        let mut chip = chip(&[]);
        chip.accumulators[0] = 0x7000;
        chip.calculate(5, 0, 0x7000);
        assert_eq!(chip.accumulators[0], 0xE000);
        assert!(chip.flags[0].overflow == [true, true] && !chip.flags[0].sign[1]);
        assert_eq!(chip.load(7, &[]), 0x8000);
        chip.calculate(5, 0, 0x9000);
        assert_eq!(chip.accumulators[0], 0x7000);
        assert!(!chip.flags[0].sign[0]);
    }

    #[test]
    fn returns_from_nested_calls() {
        let call = |to: u32| JP | 0x140 << 13 | to << 2;
        let back = 1 << 22;
        let stop = |at: u32| JP | 0x100 << 13 | at << 2;
        let program = [
            call(4),
            load(7, 2),
            stop(2),
            0,
            call(6),
            back,
            load(9, 1),
            back,
        ];
        let mut chip = chip(&program);
        chip.run_for(&mut [0; 512], 50);
        assert_eq!((chip.pc, chip.accumulators), (2, [9, 7]));
    }
}

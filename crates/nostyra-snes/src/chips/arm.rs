//! ARMv3 processor (32-bit addressing, no coprocessors, no interrupts) for the ST018.

use crate::state_codec::state_fields;

const NEGATIVE: u32 = 1 << 31;
const ZERO: u32 = 1 << 30;
const CARRY: u32 = 1 << 29;
const OVERFLOW: u32 = 1 << 28;
const IRQ_OFF: u32 = 0x80;
const FIQ_OFF: u32 = 0x40;
const USER: u32 = 0x10;
const SUPERVISOR: u32 = 0x13;
const UNDEFINED: u32 = 0x1B;

/// What the processor is connected to. Words are always read at aligned addresses.
pub trait ArmBus {
    fn read(&mut self, address: u32, byte: bool) -> u32;
    fn write(&mut self, address: u32, value: u32, byte: bool);
}

#[derive(Default)]
pub struct Arm {
    /// Register 15 is only up to date while an instruction runs.
    r: [u32; 16],
    pc: u32,
    status: u32,
    /// Registers 13 and 14 and the saved status per mode group.
    banked: [[u32; 3]; 6],
    /// Registers 8-12 of the fast interrupt mode, or of the others while it runs.
    fast: [u32; 5],
    branched: bool,
}

state_fields!(Arm: r, pc, status, banked, fast, branched);

/// Index into the banked registers; user and system mode share theirs.
fn bank(mode: u32) -> usize {
    match mode & 0x1F {
        0x11 => 1,
        0x12 => 2,
        0x13 => 3,
        0x17 => 4,
        0x1B => 5,
        _ => 0,
    }
}

impl Arm {
    pub fn reset(&mut self) {
        *self = Self {
            status: SUPERVISOR | IRQ_OFF | FIQ_OFF,
            ..Self::default()
        };
    }

    /// Runs one instruction and returns its clocks.
    pub fn step(&mut self, bus: &mut impl ArmBus) -> i32 {
        let opcode = bus.read(self.pc, false);
        self.r[15] = self.pc.wrapping_add(8);
        self.branched = false;
        let mut clocks = 1;
        if self.condition(opcode >> 28) {
            clocks += self.execute(opcode, bus);
        }
        if self.branched {
            self.pc = self.r[15] & !3;
            clocks + 2
        } else {
            self.pc = self.pc.wrapping_add(4);
            clocks
        }
    }

    fn flag(&self, mask: u32) -> bool {
        self.status & mask != 0
    }

    fn condition(&self, code: u32) -> bool {
        let met = match code >> 1 {
            0 => self.flag(ZERO),
            1 => self.flag(CARRY),
            2 => self.flag(NEGATIVE),
            3 => self.flag(OVERFLOW),
            4 => self.flag(CARRY) && !self.flag(ZERO),
            5 => self.flag(NEGATIVE) == self.flag(OVERFLOW),
            6 => !self.flag(ZERO) && self.flag(NEGATIVE) == self.flag(OVERFLOW),
            _ => true,
        };
        met == (code & 1 == 0)
    }

    fn set_register(&mut self, index: usize, value: u32) {
        self.r[index] = value;
        self.branched |= index == 15;
    }

    fn set_flags(&mut self, result: u32, carry: bool, overflow: bool) {
        self.status &= !(NEGATIVE | ZERO | CARRY | OVERFLOW);
        self.status |= result & NEGATIVE;
        for (set, mask) in [(result == 0, ZERO), (carry, CARRY), (overflow, OVERFLOW)] {
            if set {
                self.status |= mask;
            }
        }
    }

    fn set_status(&mut self, value: u32) {
        let (old, new) = (bank(self.status), bank(value));
        if old != new {
            self.banked[old][..2].copy_from_slice(&self.r[13..15]);
            self.r[13..15].copy_from_slice(&self.banked[new][..2]);
            if (old == 1) != (new == 1) {
                self.r[8..13].swap_with_slice(&mut self.fast);
            }
        }
        self.status = value;
    }

    fn exception(&mut self, mode: u32, vector: u32) {
        let (old, back) = (self.status, self.pc.wrapping_add(4));
        self.set_status(old & !0x1F | mode | IRQ_OFF);
        self.banked[bank(mode)][2] = old;
        self.r[14] = back;
        self.set_register(15, vector);
    }

    fn execute(&mut self, opcode: u32, bus: &mut impl ArmBus) -> i32 {
        match opcode >> 25 & 7 {
            0 if opcode & 0x0FC0_00F0 == 0x90 => self.multiply(opcode),
            0 if opcode & 0x0FB0_0FF0 == 0x0100_0090 => self.swap(opcode, bus),
            0 | 1 if opcode & 0x0190_0000 == 0x0100_0000 => self.move_status(opcode),
            0 | 1 => self.calculate(opcode),
            3 if opcode & 0x10 != 0 => {
                self.exception(UNDEFINED, 4);
                0
            }
            2 | 3 => self.transfer(opcode, bus),
            4 => self.transfer_block(opcode, bus),
            5 => {
                if opcode & 1 << 24 != 0 {
                    self.r[14] = self.pc.wrapping_add(4);
                }
                let distance = ((opcode << 8) as i32 >> 6) as u32;
                self.set_register(15, self.r[15].wrapping_add(distance));
                0
            }
            7 if opcode & 1 << 24 != 0 => {
                self.exception(SUPERVISOR, 8);
                0
            }
            _ => {
                self.exception(UNDEFINED, 4);
                0
            }
        }
    }

    fn multiply(&mut self, opcode: u32) -> i32 {
        let field = |shift: u32| (opcode >> shift & 15) as usize;
        let mut result = self.r[field(0)].wrapping_mul(self.r[field(8)]);
        if opcode & 1 << 21 != 0 {
            result = result.wrapping_add(self.r[field(12)]);
        }
        self.set_register(field(16), result);
        if opcode & 1 << 20 != 0 {
            self.set_flags(result, self.flag(CARRY), self.flag(OVERFLOW));
        }
        // Two bits of the multiplier per clock.
        1 + (33 - self.r[field(8)].leading_zeros() as i32) / 2
    }

    fn swap(&mut self, opcode: u32, bus: &mut impl ArmBus) -> i32 {
        let byte = opcode & 1 << 22 != 0;
        let address = self.r[(opcode >> 16 & 15) as usize];
        let old = Self::load(bus, address, byte);
        Self::save(bus, address, self.r[(opcode & 15) as usize], byte);
        self.set_register((opcode >> 12 & 15) as usize, old);
        3
    }

    fn move_status(&mut self, opcode: u32) -> i32 {
        let saved = opcode & 1 << 22 != 0;
        let group = bank(self.status);
        if opcode & 1 << 21 == 0 {
            let value = if saved {
                self.banked[group][2]
            } else {
                self.status
            };
            self.set_register((opcode >> 12 & 15) as usize, value);
            return 0;
        }
        let value = self.operand(opcode).0;
        let mut mask = 0;
        if opcode & 1 << 19 != 0 {
            mask |= 0xF000_0000;
        }
        if opcode & 1 << 16 != 0 && (saved || self.status & 0x1F != USER) {
            mask |= 0xFF;
        }
        if saved {
            let old = self.banked[group][2];
            self.banked[group][2] = old & !mask | value & mask;
        } else {
            self.set_status(self.status & !mask | value & mask);
        }
        0
    }

    /// The flexible second operand and the shifter's carry.
    fn operand(&mut self, opcode: u32) -> (u32, bool) {
        let carry = self.flag(CARRY);
        if opcode & 1 << 25 != 0 {
            let turns = opcode >> 7 & 0x1E;
            let value = (opcode & 0xFF).rotate_right(turns);
            return (value, if turns == 0 { carry } else { value >> 31 != 0 });
        }
        if opcode & 0x10 != 0 {
            // A shift count from a register takes a clock longer.
            self.r[15] = self.pc.wrapping_add(12);
            let count = self.r[(opcode >> 8 & 15) as usize] & 0xFF;
            let value = self.r[(opcode & 15) as usize];
            return if count == 0 {
                (value, carry)
            } else {
                Self::shift(value, opcode >> 5 & 3, count)
            };
        }
        let value = self.r[(opcode & 15) as usize];
        match (opcode >> 5 & 3, opcode >> 7 & 31) {
            (0, 0) => (value, carry),
            (3, 0) => (value >> 1 | u32::from(carry) << 31, value & 1 != 0),
            (kind, 0) => Self::shift(value, kind, 32),
            (kind, count) => Self::shift(value, kind, count),
        }
    }

    /// Shifts by 1-255 places.
    fn shift(value: u32, kind: u32, count: u32) -> (u32, bool) {
        let wide = u64::from(value);
        match kind {
            0 if count > 32 => (0, false),
            0 => ((wide << count) as u32, wide << count >> 32 & 1 != 0),
            1 if count > 32 => (0, false),
            1 => ((wide >> count) as u32, wide >> (count - 1) & 1 != 0),
            2 => {
                let (signed, count) = (i64::from(value as i32), count.min(32));
                ((signed >> count) as u32, signed >> (count - 1) & 1 != 0)
            }
            _ => {
                let result = value.rotate_right(count & 31);
                (result, result >> 31 != 0)
            }
        }
    }

    fn calculate(&mut self, opcode: u32) -> i32 {
        let (right, shifter_carry) = self.operand(opcode);
        let left = self.r[(opcode >> 16 & 15) as usize];
        let carry = self.flag(CARRY);
        let add = |a: u32, b: u32, carry: bool| {
            let (partial, first) = a.overflowing_add(b);
            let (sum, second) = partial.overflowing_add(u32::from(carry));
            (sum, first | second, (a ^ sum) & (b ^ sum) & NEGATIVE != 0)
        };
        let logic = |value: u32| (value, shifter_carry, self.flag(OVERFLOW));
        let operation = opcode >> 21 & 15;
        let (result, carry, overflow) = match operation {
            0 | 8 => logic(left & right),
            1 | 9 => logic(left ^ right),
            2 | 10 => add(left, !right, true),
            3 => add(right, !left, true),
            4 | 11 => add(left, right, false),
            5 => add(left, right, carry),
            6 => add(left, !right, carry),
            7 => add(right, !left, carry),
            12 => logic(left | right),
            13 => logic(right),
            14 => logic(left & !right),
            _ => logic(!right),
        };
        let target = (opcode >> 12 & 15) as usize;
        if opcode & 1 << 20 != 0 {
            if target == 15 {
                // Returns from an exception.
                self.set_status(self.banked[bank(self.status)][2]);
            } else {
                self.set_flags(result, carry, overflow);
            }
        }
        if !(8..12).contains(&operation) {
            self.set_register(target, result);
        }
        i32::from(opcode & 1 << 25 == 0 && opcode & 0x10 != 0)
    }

    /// An unaligned word comes rotated, with the addressed byte at the bottom.
    fn load(bus: &mut impl ArmBus, address: u32, byte: bool) -> u32 {
        if byte {
            bus.read(address, true) & 0xFF
        } else {
            bus.read(address & !3, false).rotate_right(address % 4 * 8)
        }
    }

    fn save(bus: &mut impl ArmBus, address: u32, value: u32, byte: bool) {
        if byte {
            bus.write(address, value & 0xFF, true);
        } else {
            bus.write(address & !3, value, false);
        }
    }

    fn transfer(&mut self, opcode: u32, bus: &mut impl ArmBus) -> i32 {
        let (base, target) = ((opcode >> 16 & 15) as usize, (opcode >> 12 & 15) as usize);
        // Unlike in calculations, the bit means a shifted register here.
        let offset = if opcode & 1 << 25 != 0 {
            self.operand(opcode & !(1 << 25)).0
        } else {
            opcode & 0xFFF
        };
        let start = self.r[base];
        let moved = if opcode & 1 << 23 != 0 {
            start.wrapping_add(offset)
        } else {
            start.wrapping_sub(offset)
        };
        let before = opcode & 1 << 24 != 0;
        let (address, byte) = (if before { moved } else { start }, opcode & 1 << 22 != 0);
        let loading = opcode & 1 << 20 != 0;
        if !loading {
            // A stored program counter is 12 ahead.
            let extra = if target == 15 { 4 } else { 0 };
            Self::save(bus, address, self.r[target].wrapping_add(extra), byte);
        }
        if !before || opcode & 1 << 21 != 0 {
            self.set_register(base, moved);
        }
        if loading {
            let value = Self::load(bus, address, byte);
            self.set_register(target, value);
        }
        if loading {
            2
        } else {
            1
        }
    }

    fn transfer_block(&mut self, opcode: u32, bus: &mut impl ArmBus) -> i32 {
        let base = (opcode >> 16 & 15) as usize;
        let bit = |n: u32| opcode & 1 << n != 0;
        let (loading, write_back, special, up, before) =
            (bit(20), bit(21), bit(22), bit(23), bit(24));
        let count = (opcode & 0xFFFF).count_ones();
        let start = self.r[base];
        let end = if up {
            start.wrapping_add(count * 4)
        } else {
            start.wrapping_sub(count * 4)
        };
        // The lowest register always goes to the lowest address.
        let mut address = if up { start } else { end };
        if before == up {
            address = address.wrapping_add(4);
        }
        let returning = special && loading && opcode & 0x8000 != 0;
        let old = self.status;
        if special && !returning {
            // Works on the user mode's registers.
            self.set_status(old & !0x1F | 0x1F);
        }
        if write_back && loading {
            self.set_register(base, end);
        }
        let mut first = true;
        for register in (0..16).filter(|n| opcode >> n & 1 != 0) {
            if loading {
                let value = bus.read(address & !3, false);
                self.set_register(register, value);
            } else {
                let extra = if register == 15 { 4 } else { 0 };
                bus.write(address & !3, self.r[register].wrapping_add(extra), false);
                if first && write_back {
                    self.set_register(base, end);
                }
            }
            first = false;
            address = address.wrapping_add(4);
        }
        if returning {
            self.set_status(self.banked[bank(old)][2]);
        } else if special {
            self.set_status(old);
        }
        count as i32 + i32::from(loading)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Memory([u32; 64]);

    impl ArmBus for Memory {
        fn read(&mut self, address: u32, byte: bool) -> u32 {
            let word = self.0[address as usize / 4 % 64];
            if byte {
                word >> (address % 4 * 8) & 0xFF
            } else {
                word
            }
        }

        fn write(&mut self, address: u32, value: u32, byte: bool) {
            let word = &mut self.0[address as usize / 4 % 64];
            let shift = address % 4 * 8;
            *word = if byte {
                *word & !(0xFF << shift) | value << shift
            } else {
                value
            };
        }
    }

    fn run(program: &[u32], steps: usize) -> (Arm, Memory) {
        let mut memory = Memory([0; 64]);
        memory.0[..program.len()].copy_from_slice(program);
        let mut arm = Arm::default();
        arm.reset();
        for _ in 0..steps {
            arm.step(&mut memory);
        }
        (arm, memory)
    }

    #[test]
    fn sums_in_a_loop() {
        let (arm, _) = run(
            &[
                0xE3A0_0000, // mov r0, #0
                0xE3A0_100A, // mov r1, #10
                0xE080_0001, // add r0, r0, r1
                0xE251_1001, // subs r1, r1, #1
                0x1AFF_FFFC, // bne to the add
                0xEAFF_FFFE, // b to itself
            ],
            40,
        );
        assert_eq!((arm.r[0], arm.r[1], arm.pc), (55, 0, 20));
    }

    #[test]
    fn stacks_registers_around_a_call() {
        let (arm, memory) = run(
            &[
                0xE3A0_D0C0, // mov sp, #0xC0
                0xE3A0_4007, // mov r4, #7
                0xEB00_0001, // bl to 0x14
                0xE1A0_5000, // mov r5, r0
                0xEAFF_FFFE, // b to itself
                0xE92D_4010, // stmfd sp!, {r4, lr}
                0xE3A0_4003, // mov r4, #3
                0xE000_0494, // mul r0, r4, r4
                0xE8BD_8010, // ldmfd sp!, {r4, pc}
            ],
            12,
        );
        assert_eq!((arm.r[4], arm.r[5], arm.r[13], arm.pc), (7, 9, 0xC0, 16));
        assert_eq!(memory.0[0xB8 / 4..0xC0 / 4], [7, 12]);
    }

    #[test]
    fn rotates_unaligned_words_and_moves_bytes() {
        let (arm, memory) = run(
            &[
                0xE59F_1010, // ldr r1, [pc, #16]
                0xE3A0_2081, // mov r2, #0x81
                0xE592_3000, // ldr r3, [r2]
                0xE5C2_1002, // strb r1, [r2, #2]
                0xE1A0_4FC1, // mov r4, r1, asr #31
                0xE1B0_50A1, // movs r5, r1, lsr #1
                0x8765_4321,
            ],
            3,
        );
        assert_eq!((arm.r[1], arm.r[3]), (0x8765_4321, 0));
        assert_eq!(memory.0[0x20], 0);
        let (arm, memory) = run(
            &[
                0xE59F_1010,
                0xE3A0_2081,
                0xE582_1000,
                0xE592_3000,
                0xE5C2_1002,
                0xE1B0_50A1,
                0x8765_4321,
            ],
            6,
        );
        assert_eq!((arm.r[3], arm.r[5]), (0x2187_6543, 0x43B2_A190));
        assert!(arm.flag(CARRY));
        assert_eq!(memory.0[0x20], 0x2165_4321);
    }

    #[test]
    fn enters_and_leaves_an_exception() {
        let (arm, _) = run(
            &[
                0xEA00_0002, // b to 0x10
                0,
                0xE1B0_F00E, // movs pc, lr
                0,
                0xE3A0_E055, // mov lr, #0x55
                0xE321_F010, // msr cpsr_c, user mode
                0xEF00_0000, // swi
                0xE3A0_0001, // mov r0, #1
            ],
            6,
        );
        assert_eq!((arm.r[0], arm.pc, arm.status & 0x1F), (1, 0x20, USER));
    }
}

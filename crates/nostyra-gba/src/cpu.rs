//! The ARM7TDMI's registers, modes and flags.

use nostyra_core_kit::state_fields;

pub const USER: u8 = 0x10;
pub const FIQ: u8 = 0x11;
pub const IRQ: u8 = 0x12;
pub const SUPERVISOR: u8 = 0x13;
pub const ABORT: u8 = 0x17;
pub const UNDEFINED: u8 = 0x1B;
pub const SYSTEM: u8 = 0x1F;

pub const IRQ_OFF: u32 = 0x80;
pub const THUMB: u32 = 0x20;

/// A clock and the time when the next opcode will have come from memory.
///
/// Every instruction fetches the opcode two places ahead. In plain memory that takes a fixed
/// time. The cartridge's prefetch unit works ahead while the processor does something else,
/// so there an opcode can be ready early or still be on its way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Time {
    pub clock: u64,
    pub ready: u64,
}

state_fields!(Time: clock, ready);

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Cpu {
    /// R15 is only right while an instruction that uses it runs.
    pub r: [u32; 16],
    /// N is bit 31.
    pub n: u32,
    /// Z is set if this is zero.
    pub z: u32,
    /// C: 0 or 1.
    pub c: u32,
    /// V is bit 31.
    pub v: u32,
    pub mode: u8,
    pub irq_off: bool,
    pub fiq_off: bool,
    pub thumb: bool,
    /// R13 and R14 of the modes that are not active, in the order of `bank`.
    pub banked: [[u32; 2]; 6],
    /// R8 to R12 of the fast interrupt mode, or of all others while that is active.
    pub high: [u32; 5],
    pub spsr: [u32; 6],
}

state_fields!(Cpu: r, n, z, c, v, mode, irq_off, fiq_off, thumb, banked, high, spsr);

fn bank(mode: u8) -> usize {
    match mode {
        FIQ => 1,
        IRQ => 2,
        SUPERVISOR => 3,
        ABORT => 4,
        UNDEFINED => 5,
        _ => 0,
    }
}

impl Cpu {
    #[inline(always)]
    pub fn reg(&self, index: u8) -> u32 {
        self.r[usize::from(index & 15)]
    }

    #[inline(always)]
    pub fn set_reg(&mut self, index: u8, value: u32) {
        self.r[usize::from(index & 15)] = value;
    }

    #[inline(always)]
    pub fn set_nz(&mut self, result: u32) {
        (self.n, self.z) = (result, result);
    }

    /// Flags and result of `a + b + carry`. Subtractions add the complement.
    #[inline(always)]
    pub fn add(&mut self, a: u32, b: u32, carry: u32) -> u32 {
        let wide = u64::from(a) + u64::from(b) + u64::from(carry);
        let result = wide as u32;
        self.c = (wide >> 32) as u32;
        self.v = (a ^ result) & (b ^ result);
        self.set_nz(result);
        result
    }

    /// Whether an instruction with this condition runs.
    #[inline(always)]
    pub fn passes(&self, condition: u8) -> bool {
        let less = (self.n ^ self.v) >> 31 != 0;
        let passes = match condition >> 1 & 7 {
            0 => self.z == 0,
            1 => self.c != 0,
            2 => self.n >> 31 != 0,
            3 => self.v >> 31 != 0,
            4 => self.c != 0 && self.z != 0,
            5 => !less,
            6 => !less && self.z != 0,
            _ => return condition & 1 == 0,
        };
        passes != (condition & 1 != 0)
    }

    pub fn cpsr(&self) -> u32 {
        self.n & 1 << 31
            | u32::from(self.z == 0) << 30
            | (self.c & 1) << 29
            | self.v >> 31 << 28
            | u32::from(self.irq_off) << 7
            | u32::from(self.fiq_off) << 6
            | u32::from(self.thumb) << 5
            | u32::from(self.mode)
    }

    pub fn set_flags(&mut self, cpsr: u32) {
        self.n = cpsr;
        self.z = !cpsr & 1 << 30;
        self.c = cpsr >> 29 & 1;
        self.v = cpsr << 3;
    }

    /// Everything but the T bit, which belongs to a jump.
    pub fn set_cpsr(&mut self, cpsr: u32) {
        self.set_flags(cpsr);
        self.irq_off = cpsr & IRQ_OFF != 0;
        self.fiq_off = cpsr & 0x40 != 0;
        self.set_mode(cpsr as u8 & 0x1F | 0x10);
    }

    pub fn set_mode(&mut self, mode: u8) {
        let (old, new) = (bank(self.mode), bank(mode));
        if old != new {
            self.banked[old] = [self.r[13], self.r[14]];
            [self.r[13], self.r[14]] = self.banked[new];
            if (old == 1) != (new == 1) {
                self.r[8..13].swap_with_slice(&mut self.high);
            }
        }
        self.mode = mode;
    }

    pub fn has_spsr(&self) -> bool {
        bank(self.mode) != 0
    }

    pub fn spsr(&self) -> u32 {
        match bank(self.mode) {
            0 => self.cpsr(),
            bank => self.spsr[bank],
        }
    }

    pub fn set_spsr(&mut self, value: u32) {
        self.spsr[bank(self.mode)] = value;
    }

    /// Registers as user mode sees them.
    pub fn user_reg(&self, index: usize) -> u32 {
        match index {
            8..=12 if self.mode == FIQ => self.high[index - 8],
            13 | 14 if bank(self.mode) != 0 => self.banked[0][index - 13],
            _ => self.r[index & 15],
        }
    }

    pub fn set_user_reg(&mut self, index: usize, value: u32) {
        match index {
            8..=12 if self.mode == FIQ => self.high[index - 8] = value,
            13 | 14 if bank(self.mode) != 0 => self.banked[0][index - 13] = value,
            _ => self.r[index & 15] = value,
        }
    }

    /// Enters an exception's mode; the caller jumps to its vector.
    pub fn except(&mut self, mode: u8, return_address: u32) {
        let cpsr = self.cpsr();
        self.set_mode(mode);
        self.set_spsr(cpsr);
        self.r[14] = return_address;
        self.irq_off = true;
        self.thumb = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_follow_the_flags() {
        for flags in 0..16u32 {
            let mut cpu = Cpu::default();
            cpu.set_cpsr(flags << 28 | 0x1F);
            assert_eq!(cpu.cpsr() >> 28, flags);
            let [v, c, z, n] = [0, 1, 2, 3].map(|bit| flags >> bit & 1 != 0);
            let expected = [
                z,
                !z,
                c,
                !c,
                n,
                !n,
                v,
                !v,
                c && !z,
                !c || z,
                n == v,
                n != v,
                !z && n == v,
                z || n != v,
                true,
                false,
            ];
            for (condition, expected) in expected.into_iter().enumerate() {
                assert_eq!(
                    cpu.passes(condition as u8),
                    expected,
                    "{condition} {flags:x}"
                );
            }
        }
    }

    #[test]
    fn each_mode_has_its_own_stack_pointer() {
        let mut cpu = Cpu {
            mode: SYSTEM,
            ..Cpu::default()
        };
        let modes = [SYSTEM, FIQ, IRQ, SUPERVISOR, ABORT, UNDEFINED];
        for mode in modes {
            cpu.set_mode(mode);
            cpu.r[13] = u32::from(mode);
            cpu.r[8] = u32::from(mode == FIQ);
        }
        for mode in modes {
            cpu.set_mode(mode);
            assert_eq!(cpu.r[13], u32::from(mode));
            assert_eq!(cpu.r[8], u32::from(mode == FIQ));
            assert_eq!(cpu.user_reg(13), u32::from(SYSTEM));
        }
    }
}

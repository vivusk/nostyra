//! Shifts and rotations.

use super::address::*;
use super::size::{Size, Word};
use super::{M68k, M68kBus};

pub(super) const ARITHMETIC: u8 = 0;
pub(super) const LOGICAL: u8 = 1;
pub(super) const ROTATE_EXTENDED: u8 = 2;
pub(super) const ROTATE: u8 = 3;

impl M68k {
    /// `value` is no wider than its size; `count` is 0 to 63.
    #[inline]
    fn shift<S: Size, const KIND: u8, const LEFT: bool>(&mut self, value: u32, count: u32) -> u32 {
        self.v = 0;
        let result = match (KIND, LEFT) {
            (ROTATE, true) => {
                let turned = S::rotate_left(value, count % S::BITS);
                self.c = if count == 0 { 0 } else { turned & 1 };
                turned
            }
            (ROTATE, false) => {
                let turned = S::rotate_left(value, (S::BITS - count % S::BITS) % S::BITS);
                self.c = if count == 0 {
                    0
                } else {
                    turned >> (S::BITS - 1) & 1
                };
                turned
            }
            (ROTATE_EXTENDED, _) => self.rotate_extended::<S>(value, count, LEFT),
            (_, true) => {
                let wide = u64::from(value) << count;
                if count == 0 {
                    self.c = 0;
                } else {
                    self.c = (wide >> S::BITS) as u32 & 1;
                    self.x = self.c;
                }
                if KIND == ARITHMETIC && count != 0 {
                    // Overflow if the sign was ever different on the way.
                    let signs = S::top(value);
                    let kept = if count >= S::BITS {
                        signs == 0
                    } else {
                        let passed = signs as i32 >> (31 - count);
                        passed == 0 || passed == -1
                    };
                    self.v = if kept { 0 } else { 1 << 31 };
                }
                wide as u32 & S::MASK
            }
            (_, false) => {
                let wide = if KIND == ARITHMETIC {
                    i64::from(S::sign_extend(value) as i32) << 1
                } else {
                    i64::from(value) << 1
                };
                let shifted = wide >> count;
                if count == 0 {
                    self.c = 0;
                } else {
                    self.c = shifted as u32 & 1;
                    self.x = self.c;
                }
                (shifted >> 1) as u32 & S::MASK
            }
        };
        self.n = S::top(result);
        self.z = result;
        result
    }

    fn rotate_extended<S: Size>(&mut self, value: u32, count: u32, left: bool) -> u32 {
        // The extend flag is one more bit on top.
        let width = S::BITS + 1;
        let mut count = count % width;
        if !left {
            count = (width - count) % width;
        }
        let all = u64::from(value) | u64::from(self.x) << S::BITS;
        let turned = all << count | all >> (width - count);
        self.x = (turned >> S::BITS) as u32 & 1;
        self.c = self.x;
        turned as u32 & S::MASK
    }

    /// A data register, by a count in the opcode or, with `BY`, in another register.
    pub(super) fn op_shift<
        BUS: M68kBus,
        S: Size,
        const KIND: u8,
        const LEFT: bool,
        const BY: bool,
    >(
        &mut self,
        _: &mut BUS,
        opcode: u16,
    ) {
        let count = if BY {
            self.r[upper(opcode)] & 63
        } else {
            (upper(opcode) as u32).wrapping_sub(1) % 8 + 1
        };
        self.spend(if S::LONG { 8 } else { 6 } + 2 * count as i32);
        let register = usize::from(opcode & 7);
        let result = self.shift::<S, KIND, LEFT>(self.r[register] & S::MASK, count);
        S::merge(&mut self.r[register], result);
    }

    /// A word in memory, by one.
    pub(super) fn op_shift_memory<BUS: M68kBus, const KIND: u8, const LEFT: bool, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        self.spend(const { 8 + cycles::<Word>(M) });
        self.modify::<BUS, Word, M>(bus, opcode, |cpu, old| {
            cpu.shift::<Word, KIND, LEFT>(old, 1)
        });
    }
}

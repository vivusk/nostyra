//! Multiplying and dividing. The time depends on the operands.

use super::address::*;
use super::size::{Long, Word};
use super::{M68k, M68kBus};

impl M68k {
    pub(super) fn op_multiply<BUS: M68kBus, const SIGNED: bool, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        let value = self.operand::<BUS, Word, M>(bus, opcode);
        let register = upper(opcode);
        let other = self.r[register];
        let (result, steps) = if SIGNED {
            let result = i32::from(value as i16).wrapping_mul(i32::from(other as i16));
            // Every change between neighbouring bits is one step.
            (result as u32, (value << 1 ^ value) & 0xFFFF)
        } else {
            (value * (other & 0xFFFF), value)
        };
        self.spend(2 * steps.count_ones() as i32 + const { 38 + cycles::<Word>(M) });
        self.r[register] = result;
        self.logic_flags::<Long>(result);
    }

    pub(super) fn op_divide<BUS: M68kBus, const SIGNED: bool, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        self.spend(const { cycles::<Word>(M) });
        let divisor = self.operand::<BUS, Word, M>(bus, opcode);
        let register = upper(opcode);
        let dividend = self.r[register];
        self.c = 0;
        if divisor == 0 {
            self.spend(38);
            (self.n, self.z, self.v) = (0, 1, 0);
            return self.exception(bus, 5, self.time.pc);
        }
        let (quotient, remainder) = if SIGNED {
            self.spend(signed_cycles(dividend as i32, divisor as i16));
            let (dividend, divisor) = (i64::from(dividend as i32), i64::from(divisor as i16));
            let quotient = dividend / divisor;
            (
                i16::try_from(quotient).ok().map(|q| q as u16),
                dividend % divisor,
            )
        } else {
            self.spend(unsigned_cycles(dividend, divisor));
            let quotient = u16::try_from(dividend / divisor).ok();
            (quotient, i64::from(dividend % divisor))
        };
        if let Some(quotient) = quotient {
            self.r[register] = (remainder as u32) << 16 | u32::from(quotient);
            self.logic_flags::<Word>(quotient.into());
        } else {
            // The other flags stay.
            self.v = 1 << 31;
        }
    }

    pub(super) fn op_chk<BUS: M68kBus, const M: u8>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(const { 10 + cycles::<Word>(M) });
        let limit = self.operand::<BUS, Word, M>(bus, opcode) as i16;
        let value = self.r[upper(opcode)] as i16;
        (self.z, self.v, self.c) = (1, 0, 0);
        if value > limit || value < 0 {
            // Finding a negative value takes a step more.
            self.spend(if value > limit { 28 } else { 30 });
            self.n = i32::from(value) as u32;
            self.exception(bus, 6, self.time.pc);
        }
    }
}

/// The processor subtracts bit by bit; how long that takes depends on the bits it finds.
fn unsigned_cycles(dividend: u32, divisor: u32) -> i32 {
    if dividend >> 16 >= divisor {
        return 10;
    }
    let divisor = divisor << 16;
    let mut rest = dividend;
    let mut cycles = 38;
    for _ in 0..15 {
        let carry = rest >> 31 != 0;
        rest <<= 1;
        if carry {
            rest = rest.wrapping_sub(divisor);
        } else {
            cycles += 2;
            if rest >= divisor {
                rest -= divisor;
                cycles -= 1;
            }
        }
    }
    cycles * 2
}

fn signed_cycles(dividend: i32, divisor: i16) -> i32 {
    let mut cycles = if dividend < 0 { 7 } else { 6 };
    let (high, size) = (
        dividend.unsigned_abs() >> 16,
        u32::from(divisor.unsigned_abs()),
    );
    if high >= size {
        return (cycles + 2) * 2;
    }
    cycles += 55;
    if divisor >= 0 {
        cycles += if dividend >= 0 { -1 } else { 1 };
    }
    let quotient = dividend.unsigned_abs() / size;
    // One step more for each 0 among the upper 15 bits.
    cycles += (!quotient & 0xFFFE).count_ones() as i32;
    cycles * 2
}

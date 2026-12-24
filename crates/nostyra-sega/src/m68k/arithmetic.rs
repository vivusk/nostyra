//! Adding, subtracting and comparing.

use super::address::*;
use super::size::{Byte, Long, Size};
use super::{M68k, M68kBus};

pub(super) const ADD: u8 = 0;
pub(super) const SUB: u8 = 1;
pub(super) const CMP: u8 = 2;
pub(super) const AND: u8 = 3;
pub(super) const OR: u8 = 4;
pub(super) const EOR: u8 = 5;

pub(super) const NEG: u8 = 0;
pub(super) const NEGX: u8 = 1;
pub(super) const NOT: u8 = 2;
pub(super) const CLR: u8 = 3;

const fn is_direct(mode: u8) -> bool {
    matches!(mode, DATA | ADDRESS | IMMEDIATE)
}

impl M68k {
    #[inline]
    fn add<S: Size>(&mut self, a: u32, b: u32) -> u32 {
        let (a, b) = (S::top(a), S::top(b));
        let (result, carry) = a.overflowing_add(b);
        self.n = result;
        self.z = result;
        self.v = (a ^ result) & (b ^ result);
        self.c = carry.into();
        self.x = self.c;
        result >> S::SHIFT
    }

    /// A minus B; does not touch the extend flag.
    #[inline]
    fn compare<S: Size>(&mut self, a: u32, b: u32) -> u32 {
        let (a, b) = (S::top(a), S::top(b));
        let (result, carry) = a.overflowing_sub(b);
        self.n = result;
        self.z = result;
        self.v = (a ^ b) & (a ^ result);
        self.c = carry.into();
        result >> S::SHIFT
    }

    #[inline]
    fn subtract<S: Size>(&mut self, a: u32, b: u32) -> u32 {
        let result = self.compare::<S>(a, b);
        self.x = self.c;
        result
    }

    /// With the extend flag; the zero flag can only be cleared.
    #[inline]
    fn add_extended<S: Size>(&mut self, a: u32, b: u32) -> u32 {
        let wide = u64::from(a) + u64::from(b) + u64::from(self.x);
        let result = wide as u32 & S::MASK;
        self.n = S::top(result);
        self.v = S::top((a ^ result) & (b ^ result));
        self.z |= result;
        self.c = (wide >> S::BITS) as u32 & 1;
        self.x = self.c;
        result
    }

    #[inline]
    fn subtract_extended<S: Size>(&mut self, a: u32, b: u32) -> u32 {
        let wide = u64::from(a)
            .wrapping_sub(b.into())
            .wrapping_sub(self.x.into());
        let result = wide as u32 & S::MASK;
        self.n = S::top(result);
        self.v = S::top((a ^ b) & (a ^ result));
        self.z |= result;
        self.c = (wide >> S::BITS) as u32 & 1;
        self.x = self.c;
        result
    }

    #[inline]
    fn calculate<S: Size, const OP: u8>(&mut self, a: u32, b: u32) -> u32 {
        match OP {
            ADD => return self.add::<S>(a, b),
            SUB => return self.subtract::<S>(a, b),
            CMP => return self.compare::<S>(a, b),
            _ => {}
        }
        let result = match OP {
            AND => a & b,
            OR => a | b,
            _ => a ^ b,
        };
        self.logic_flags::<S>(result);
        result
    }

    /// `OP <ea>,Dn`
    pub(super) fn op_to_register<BUS: M68kBus, S: Size, const OP: u8, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        self.spend(
            const {
                cycles::<S>(M)
                    + match (S::LONG, OP, is_direct(M)) {
                        (false, ..) => 4,
                        (true, CMP, _) | (true, _, false) => 6,
                        _ => 8,
                    }
            },
        );
        let value = self.operand::<BUS, S, M>(bus, opcode);
        let register = upper(opcode);
        let result = self.calculate::<S, OP>(self.r[register] & S::MASK, value);
        if OP != CMP {
            S::merge(&mut self.r[register], result);
        }
    }

    /// `OP Dn,<ea>`
    pub(super) fn op_from_register<BUS: M68kBus, S: Size, const OP: u8, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        self.spend(const { modify_cycles::<S>(M, 4, 8) });
        let value = self.r[upper(opcode)] & S::MASK;
        self.modify::<BUS, S, M>(bus, opcode, |cpu, old| cpu.calculate::<S, OP>(old, value));
    }

    /// `OP #value,<ea>`
    pub(super) fn op_immediate<BUS: M68kBus, S: Size, const OP: u8, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        let value = S::immediate(self, bus);
        if OP == CMP {
            self.spend(
                const {
                    cycles::<S>(M)
                        + match (S::LONG, M) {
                            (false, _) => 8,
                            (true, DATA) => 14,
                            _ => 12,
                        }
                },
            );
            let old = self.operand::<BUS, S, M>(bus, opcode);
            self.compare::<S>(old, value);
        } else {
            let own = if S::LONG { 8 } else { 4 };
            self.spend(own + const { modify_cycles::<S>(M, 4, 8) });
            self.modify::<BUS, S, M>(bus, opcode, |cpu, old| cpu.calculate::<S, OP>(old, value));
        }
    }

    /// ADDA, SUBA and CMPA
    pub(super) fn op_address<BUS: M68kBus, S: Size, const OP: u8, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        self.spend(
            const {
                cycles::<S>(M)
                    + match (OP, S::LONG, is_direct(M)) {
                        (CMP, ..) | (_, true, false) => 6,
                        _ => 8,
                    }
            },
        );
        let value = S::sign_extend(self.operand::<BUS, S, M>(bus, opcode));
        let register = upper(opcode) | 8;
        let old = self.r[register];
        match OP {
            ADD => self.r[register] = old.wrapping_add(value),
            SUB => self.r[register] = old.wrapping_sub(value),
            _ => {
                self.compare::<Long>(old, value);
            }
        }
    }

    /// ADDQ and SUBQ
    pub(super) fn op_quick<BUS: M68kBus, S: Size, const OP: u8, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        let value = (upper(opcode) as u32).wrapping_sub(1) % 8 + 1;
        if M == ADDRESS {
            // Always the whole register, and no flags.
            self.spend(8);
            let register = &mut self.r[usize::from(opcode & 7) | 8];
            *register = if OP == ADD {
                register.wrapping_add(value)
            } else {
                register.wrapping_sub(value)
            };
            return;
        }
        self.spend(const { modify_cycles::<S>(M, 4, 8) });
        self.modify::<BUS, S, M>(bus, opcode, |cpu, old| cpu.calculate::<S, OP>(old, value));
    }

    /// NEG, NEGX, NOT and CLR
    pub(super) fn op_single<BUS: M68kBus, S: Size, const OP: u8, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        self.spend(const { modify_cycles::<S>(M, 4, 6) });
        self.modify::<BUS, S, M>(bus, opcode, |cpu, old| match OP {
            NEG => cpu.subtract::<S>(0, old),
            NEGX => cpu.subtract_extended::<S>(0, old),
            _ => {
                let result = if OP == NOT { !old & S::MASK } else { 0 };
                cpu.logic_flags::<S>(result);
                result
            }
        });
    }

    pub(super) fn op_tst<BUS: M68kBus, S: Size, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        self.spend(const { 4 + cycles::<S>(M) });
        let value = self.operand::<BUS, S, M>(bus, opcode);
        self.logic_flags::<S>(value);
    }

    /// ADDX and SUBX, between registers or from memory to memory.
    pub(super) fn op_extended<BUS: M68kBus, S: Size, const OP: u8, const MEMORY: bool>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        let calculate = |cpu: &mut Self, a, b| {
            if OP == ADD {
                cpu.add_extended::<S>(a, b)
            } else {
                cpu.subtract_extended::<S>(a, b)
            }
        };
        if MEMORY {
            self.spend(if S::LONG { 30 } else { 18 });
            let from = self.address::<BUS, S, PREDECREMENT>(bus, opcode);
            let b = S::read(self, bus, from);
            let to = self.address::<BUS, S, PREDECREMENT>(bus, opcode >> 9);
            let a = S::read(self, bus, to);
            let result = calculate(self, a, b);
            S::write(self, bus, to, result);
        } else {
            self.spend(if S::LONG { 8 } else { 4 });
            let b = self.r[usize::from(opcode & 7)] & S::MASK;
            let register = upper(opcode);
            let result = calculate(self, self.r[register] & S::MASK, b);
            S::merge(&mut self.r[register], result);
        }
    }

    pub(super) fn op_cmpm<BUS: M68kBus, S: Size>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(if S::LONG { 20 } else { 12 });
        let b = self.operand::<BUS, S, POSTINCREMENT>(bus, opcode);
        let a = self.operand::<BUS, S, POSTINCREMENT>(bus, opcode >> 9);
        self.compare::<S>(a, b);
    }

    fn add_decimal(&mut self, a: u32, b: u32) -> u32 {
        let binary = a + b + self.x;
        let low = (a & 0xF) + (b & 0xF) + self.x;
        let mut result = binary;
        if low > 9 {
            result += 6;
        }
        self.c = u32::from(result > 0x9F);
        if self.c != 0 {
            result += 0x60;
        }
        self.decimal_flags(result, !binary & result);
        result & 0xFF
    }

    fn subtract_decimal(&mut self, a: u32, b: u32) -> u32 {
        let binary = a.wrapping_sub(b).wrapping_sub(self.x);
        let low = (a & 0xF).wrapping_sub(b & 0xF).wrapping_sub(self.x);
        let mut result = binary;
        if low > 0xF {
            result = result.wrapping_sub(6);
        }
        let borrow = binary > 0xFF;
        self.c = u32::from(result > 0xFF);
        if borrow {
            result = result.wrapping_sub(0x60);
        }
        self.decimal_flags(result, binary & !result);
        result & 0xFF
    }

    fn decimal_flags(&mut self, result: u32, overflow: u32) {
        self.x = self.c;
        self.z |= result & 0xFF;
        self.n = Byte::top(result);
        self.v = Byte::top(overflow);
    }

    /// ABCD and SBCD
    pub(super) fn op_decimal<BUS: M68kBus, const OP: u8, const MEMORY: bool>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        let calculate = |cpu: &mut Self, a, b| {
            if OP == ADD {
                cpu.add_decimal(a, b)
            } else {
                cpu.subtract_decimal(a, b)
            }
        };
        if MEMORY {
            self.spend(18);
            let b = self.operand::<BUS, Byte, PREDECREMENT>(bus, opcode);
            self.modify::<BUS, Byte, PREDECREMENT>(bus, opcode >> 9, |cpu, a| calculate(cpu, a, b));
        } else {
            self.spend(6);
            let b = self.r[usize::from(opcode & 7)] & 0xFF;
            self.modify::<BUS, Byte, DATA>(bus, opcode >> 9, |cpu, a| calculate(cpu, a, b));
        }
    }

    pub(super) fn op_nbcd<BUS: M68kBus, const M: u8>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(const { modify_cycles::<Byte>(M, 6, 6) });
        self.modify::<BUS, Byte, M>(bus, opcode, |cpu, old| cpu.subtract_decimal(0, old));
    }
}

/// Cycles to read, change and write an operand; the last two are for data registers.
pub(super) const fn modify_cycles<S: Size>(mode: u8, short: i32, long: i32) -> i32 {
    match (mode, S::LONG) {
        (DATA, false) => short,
        (DATA, true) => long,
        (_, false) => 8 + cycles::<S>(mode),
        (_, true) => 12 + cycles::<S>(mode),
    }
}

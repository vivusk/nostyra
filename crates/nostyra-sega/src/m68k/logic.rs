//! Status register, conditions set as bytes, and TAS.

use super::address::*;
use super::arithmetic::{modify_cycles, AND, OR};
use super::size::{Byte, Word};
use super::{M68k, M68kBus};

impl M68k {
    /// One of the 16 conditions.
    #[inline]
    pub(super) fn condition<const CC: u8>(&self) -> bool {
        let (n, z) = (self.n >> 31 != 0, self.z == 0);
        let (v, c) = (self.v >> 31 != 0, self.c != 0);
        match CC {
            0 => true,
            1 => false,
            2 => !c && !z,
            3 => c || z,
            4 => !c,
            5 => c,
            6 => !z,
            7 => z,
            8 => !v,
            9 => v,
            10 => !n,
            11 => n,
            12 => n == v,
            13 => n != v,
            14 => n == v && !z,
            _ => n != v || z,
        }
    }

    pub(super) fn condition_by_number(&self, number: u16) -> bool {
        match number & 0xF {
            0 => self.condition::<0>(),
            1 => self.condition::<1>(),
            2 => self.condition::<2>(),
            3 => self.condition::<3>(),
            4 => self.condition::<4>(),
            5 => self.condition::<5>(),
            6 => self.condition::<6>(),
            7 => self.condition::<7>(),
            8 => self.condition::<8>(),
            9 => self.condition::<9>(),
            10 => self.condition::<10>(),
            11 => self.condition::<11>(),
            12 => self.condition::<12>(),
            13 => self.condition::<13>(),
            14 => self.condition::<14>(),
            _ => self.condition::<15>(),
        }
    }

    pub(super) fn op_scc<BUS: M68kBus, const M: u8>(&mut self, bus: &mut BUS, opcode: u16) {
        let set = self.condition_by_number(opcode >> 8);
        self.spend(const { modify_cycles::<Byte>(M, 4, 4) });
        if M == DATA && set {
            self.spend(2);
        }
        self.modify::<BUS, Byte, M>(bus, opcode, |_, _| if set { 0xFF } else { 0 });
    }

    /// The Mega Drive's bus does not let TAS write to memory; games rely on that.
    pub(super) fn op_tas<BUS: M68kBus, const M: u8>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(
            const {
                match M {
                    DATA => 4,
                    mode => 10 + cycles::<Byte>(mode),
                }
            },
        );
        let value = self.operand::<BUS, Byte, M>(bus, opcode);
        self.logic_flags::<Byte>(value);
        if M == DATA {
            self.r[usize::from(opcode & 7)] |= 0x80;
        }
    }

    pub(super) fn op_move_from_sr<BUS: M68kBus, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        self.spend(const { modify_cycles::<Word>(M, 6, 6) });
        let sr = self.sr();
        self.modify::<BUS, Word, M>(bus, opcode, |_, _| sr.into());
    }

    pub(super) fn op_move_to_ccr<BUS: M68kBus, const M: u8>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(const { 12 + cycles::<Word>(M) });
        let value = self.operand::<BUS, Word, M>(bus, opcode);
        self.set_ccr(value as u16);
    }

    pub(super) fn op_move_to_sr<BUS: M68kBus, const M: u8>(&mut self, bus: &mut BUS, opcode: u16) {
        if !self.supervisor {
            return self.privilege_violation(bus);
        }
        self.spend(const { 12 + cycles::<Word>(M) });
        let value = self.operand::<BUS, Word, M>(bus, opcode);
        self.set_sr(value as u16);
    }

    /// ORI, ANDI and EORI to CCR or, with `ALL`, to SR.
    pub(super) fn op_immediate_sr<BUS: M68kBus, const OP: u8, const ALL: bool>(
        &mut self,
        bus: &mut BUS,
        _: u16,
    ) {
        if ALL && !self.supervisor {
            return self.privilege_violation(bus);
        }
        self.spend(20);
        let value = self.fetch(bus);
        let old = self.sr();
        let result = match OP {
            AND => old & value,
            OR => old | value,
            _ => old ^ value,
        };
        if ALL {
            self.set_sr(result);
        } else {
            self.set_ccr(result);
        }
    }
}

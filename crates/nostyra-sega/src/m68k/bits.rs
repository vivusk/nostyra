//! Single bits.

use super::address::*;
use super::size::Byte;
use super::{M68k, M68kBus};

pub(super) const TEST: u8 = 0;
pub(super) const CHANGE: u8 = 1;
pub(super) const CLEAR: u8 = 2;

impl M68k {
    /// BTST, BCHG, BCLR and BSET; the bit's number is in a register or, with `FIXED`, in the
    /// next word.
    pub(super) fn op_bit<BUS: M68kBus, const OP: u8, const M: u8, const FIXED: bool>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        let number = if FIXED {
            self.spend(4);
            self.fetch(bus).into()
        } else {
            self.r[upper(opcode)]
        };
        let change = |value: u32, bit: u32| match OP {
            CHANGE => value ^ bit,
            CLEAR => value & !bit,
            _ => value | bit,
        };
        if M == DATA {
            let bit = 1 << (number & 31);
            let register = usize::from(opcode & 7);
            self.z = self.r[register] & bit;
            let more = if bit > 0xFFFF { 2 } else { 0 };
            match OP {
                TEST => return self.spend(6),
                CLEAR => self.spend(8 + more),
                _ => self.spend(6 + more),
            }
            self.r[register] = change(self.r[register], bit);
            return;
        }
        let bit = 1 << (number & 7);
        if OP == TEST {
            self.spend(
                const { 4 + cycles::<Byte>(M) + if matches!(M, IMMEDIATE) { 2 } else { 0 } },
            );
            self.z = self.operand::<BUS, Byte, M>(bus, opcode) & bit;
            return;
        }
        self.spend(const { 8 + cycles::<Byte>(M) });
        self.modify::<BUS, Byte, M>(bus, opcode, |cpu, old| {
            cpu.z = old & bit;
            change(old, bit)
        });
    }
}

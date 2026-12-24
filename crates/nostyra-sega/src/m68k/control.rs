//! Jumps, exceptions and the rest.

use super::address::*;
use super::size::Word;
use super::{M68k, M68kBus, CYCLE};

impl M68k {
    #[inline]
    fn branch_target<BUS: M68kBus, const WORD: bool>(&mut self, bus: &mut BUS, opcode: u16) -> u32 {
        let base = self.time.pc;
        let distance = if WORD {
            i32::from(self.fetch(bus) as i16)
        } else {
            i32::from(opcode as i8)
        };
        base.wrapping_add_signed(distance)
    }

    pub(super) fn op_bcc<BUS: M68kBus, const CC: u8, const WORD: bool>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        let target = self.branch_target::<BUS, WORD>(bus, opcode);
        if self.condition::<CC>() {
            self.spend(10);
            let from = self.time.pc;
            self.time.pc = target;
            self.jumped(bus, from);
        } else {
            self.spend(if WORD { 12 } else { 8 });
        }
    }

    pub(super) fn op_bsr<BUS: M68kBus, const WORD: bool>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(18);
        let target = self.branch_target::<BUS, WORD>(bus, opcode);
        self.push32(bus, self.time.pc);
        self.time.pc = target;
    }

    pub(super) fn op_dbcc<BUS: M68kBus, const CC: u8>(&mut self, bus: &mut BUS, opcode: u16) {
        let target = self.branch_target::<BUS, true>(bus, opcode);
        if self.condition::<CC>() {
            return self.spend(12);
        }
        let register = &mut self.r[usize::from(opcode & 7)];
        let mut count = *register as u16;
        if target.wrapping_add(4) == self.time.pc && count > 1 && crate::skipping() {
            // The loop is this instruction alone: a delay. Do what fits at once.
            let time = self.time.until - self.time.clock;
            let passes = ((time - 1) / (10 * CYCLE)).clamp(0, i32::from(count) - 1);
            count -= passes as u16;
            self.time.clock += passes * 10 * CYCLE;
        }
        let left = count.wrapping_sub(1);
        *register = *register & 0xFFFF_0000 | u32::from(left);
        if left == 0xFFFF {
            self.spend(14);
        } else {
            self.spend(10);
            self.time.pc = target;
        }
    }

    pub(super) fn op_jmp<BUS: M68kBus, const M: u8>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(const { jump_cycles(M) });
        let from = self.time.pc;
        self.time.pc = self.address::<BUS, Word, M>(bus, opcode) & 0xFF_FFFF;
        self.jumped(bus, from);
    }

    pub(super) fn op_jsr<BUS: M68kBus, const M: u8>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(const { 8 + jump_cycles(M) });
        let target = self.address::<BUS, Word, M>(bus, opcode);
        self.push32(bus, self.time.pc);
        self.time.pc = target & 0xFF_FFFF;
    }

    pub(super) fn op_rts<BUS: M68kBus>(&mut self, bus: &mut BUS, _: u16) {
        self.spend(16);
        self.time.pc = self.pop32(bus) & 0xFF_FFFF;
    }

    pub(super) fn op_rtr<BUS: M68kBus>(&mut self, bus: &mut BUS, _: u16) {
        self.spend(20);
        let ccr = self.pop16(bus);
        self.set_ccr(ccr);
        self.time.pc = self.pop32(bus) & 0xFF_FFFF;
    }

    pub(super) fn op_rte<BUS: M68kBus>(&mut self, bus: &mut BUS, _: u16) {
        if !self.supervisor {
            return self.privilege_violation(bus);
        }
        self.spend(20);
        let sr = self.pop16(bus);
        self.time.pc = self.pop32(bus) & 0xFF_FFFF;
        self.set_sr(sr);
    }

    pub(super) fn op_trap<BUS: M68kBus>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(34);
        self.exception(bus, 32 + u32::from(opcode & 0xF), self.time.pc);
    }

    pub(super) fn op_trapv<BUS: M68kBus>(&mut self, bus: &mut BUS, _: u16) {
        if self.v >> 31 != 0 {
            self.spend(34);
            self.exception(bus, 7, self.time.pc);
        } else {
            self.spend(4);
        }
    }

    pub(super) fn op_nop<BUS: M68kBus>(&mut self, _: &mut BUS, _: u16) {
        self.spend(4);
    }

    pub(super) fn op_reset<BUS: M68kBus>(&mut self, bus: &mut BUS, _: u16) {
        if !self.supervisor {
            return self.privilege_violation(bus);
        }
        self.spend(132);
        bus.reset_devices();
    }

    pub(super) fn op_stop<BUS: M68kBus>(&mut self, bus: &mut BUS, _: u16) {
        if !self.supervisor {
            return self.privilege_violation(bus);
        }
        self.spend(4);
        let sr = self.fetch(bus);
        self.set_sr(sr);
        self.stopped = true;
    }

    pub(super) fn op_move_usp<BUS: M68kBus, const STORE: bool>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        if !self.supervisor {
            return self.privilege_violation(bus);
        }
        self.spend(4);
        let register = usize::from(opcode & 7) | 8;
        if STORE {
            self.r[register] = self.other_sp;
        } else {
            self.other_sp = self.r[register];
        }
    }

    pub(super) fn privilege_violation<BUS: M68kBus>(&mut self, bus: &mut BUS) {
        self.spend(34);
        self.exception(bus, 8, self.time.pc.wrapping_sub(2));
    }

    pub(super) fn op_illegal<BUS: M68kBus>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(34);
        let vector = match opcode >> 12 {
            0xA => 10,
            0xF => 11,
            _ => 4,
        };
        self.exception(bus, vector, self.time.pc.wrapping_sub(2));
    }
}

const fn jump_cycles(mode: u8) -> i32 {
    match mode {
        INDIRECT => 8,
        DISPLACED | SHORT | PC_DISPLACED => 10,
        ABSOLUTE => 12,
        _ => 14,
    }
}

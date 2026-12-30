//! Integer instructions, loads and stores, branches.

use super::cpu::Quad;
use super::op::{branches, cycles, ends_block, stands_alone, Op, LONGEST};
use crate::console::Console;

const fn wide(value: u32) -> u64 {
    value as i32 as i64 as u64
}

impl Console {
    /// Runs one block. Time and interrupts are looked at between blocks only, here as in
    /// translated code.
    pub fn interpret_block(&mut self) {
        for count in 0..LONGEST {
            let pc = self.cpu.pc;
            let code = self.code_at(pc);
            if Op(code).is_plain() {
                self.cpu.slice -= 1;
                self.cpu.pc = pc.wrapping_add(4);
                self.execute_here(code);
                continue;
            }
            // The vector and the floating-point unit, apart from their branches.
            let op = Op(code);
            if op.kind() == 18 && op.rs() != 8 {
                self.cpu.slice -= cycles(code) as i32;
                self.cpu.pc = pc.wrapping_add(4);
                self.vector_unit(op);
                continue;
            }
            if op.kind() == 17 && op.rs() != 8 {
                self.cpu.slice -= cycles(code) as i32;
                self.cpu.pc = pc.wrapping_add(4);
                self.floating(op);
                continue;
            }
            if branches(code) {
                let slot = self.code_at(pc.wrapping_add(4));
                if count == 0 || !stands_alone(code, slot) {
                    self.cpu.slice -= 1;
                    self.branch(code, slot, pc);
                }
                return;
            }
            self.cpu.slice -= cycles(code) as i32;
            self.cpu.pc = pc.wrapping_add(4);
            self.execute(code);
            if ends_block(code) {
                return;
            }
        }
    }

    /// A branch with its delay slot.
    fn branch(&mut self, code: u32, slot: u32, pc: u32) {
        let (goal, likely) = self.goal(code, pc);
        let after = pc.wrapping_add(8);
        if goal.is_none() && likely {
            self.cpu.pc = after;
            return;
        }
        self.cpu.slice -= cycles(slot) as i32;
        self.cpu.pc = goal.unwrap_or(after);
        self.execute(slot);
    }

    /// Where a branch goes, if it is taken, and whether it skips its delay slot if not.
    fn goal(&mut self, code: u32, pc: u32) -> (Option<u32>, bool) {
        let op = Op(code);
        let (rs, rt) = (op.rs(), op.rt());
        let s = self.cpu.r(rs) as i64;
        let near = |taken: bool| taken.then(|| op.near(pc));
        let link = wide(pc.wrapping_add(8));
        match op.kind() {
            0 => {
                let goal = s as u32;
                if op.function() == 9 {
                    self.cpu.set(op.rd(), link);
                }
                (Some(goal), false)
            }
            1 => {
                let taken = (s < 0) == (rt & 1 == 0);
                if rt & 16 != 0 {
                    self.cpu.set(31, link);
                }
                (near(taken), rt & 2 != 0)
            }
            2 => (Some(op.far(pc)), false),
            3 => {
                self.cpu.set(31, link);
                (Some(op.far(pc)), false)
            }
            kind @ (4..=7 | 20..=23) => {
                let taken = match kind & 3 {
                    0 => s == self.cpu.r(rt) as i64,
                    1 => s != self.cpu.r(rt) as i64,
                    2 => s <= 0,
                    _ => s > 0,
                };
                (near(taken), kind >= 20)
            }
            kind => {
                let set = match kind {
                    16 => self.dma_condition(),
                    17 => self.cpu.fcr31 & super::cpu::fcr31::CONDITION != 0,
                    _ => self.ask_vu1_busy(),
                };
                (near(set == (rt & 1 != 0)), rt & 2 != 0)
            }
        }
    }

    /// Runs an instruction that is no branch. `pc` is already behind it.
    pub fn execute(&mut self, code: u32) {
        self.execute_here(code);
    }

    #[inline(always)]
    fn execute_here(&mut self, code: u32) {
        let op = Op(code);
        let (rs, rt) = (op.rs(), op.rt());
        let at = self.cpu.r32(rs).wrapping_add(op.simm());
        let cpu = &mut self.cpu;
        match op.kind() {
            0 => self.special(op),
            1 => match rt {
                24 => cpu.sa = (cpu.r32(rs) ^ op.uimm()) & 15,
                25 => cpu.sa = (cpu.r32(rs) ^ op.uimm()) << 1 & 14,
                _ => self.stray(code),
            },
            8 | 9 => cpu.set32(rt, at),
            10 => cpu.set(rt, u64::from((cpu.r(rs) as i64) < wide(op.simm()) as i64)),
            11 => cpu.set(rt, u64::from(cpu.r(rs) < wide(op.simm()))),
            12 => cpu.set(rt, cpu.r(rs) & u64::from(op.uimm())),
            13 => cpu.set(rt, cpu.r(rs) | u64::from(op.uimm())),
            14 => cpu.set(rt, cpu.r(rs) ^ u64::from(op.uimm())),
            15 => cpu.set32(rt, op.uimm() << 16),
            16 => self.system(op),
            17 => self.floating(op),
            18 => self.vector_unit(op),
            24 | 25 => cpu.set(rt, cpu.r(rs).wrapping_add(wide(op.simm()))),
            26 => {
                let (s, old) = (at & 7, cpu.r(rt));
                let value = self.read64(at & !7);
                let kept = old & (0x00FF_FFFF_FFFF_FFFF >> (8 * s));
                self.cpu.set(rt, kept | value << (56 - 8 * s));
            }
            27 => {
                let (s, old) = (at & 7, cpu.r(rt));
                let value = self.read64(at & !7);
                let kept = old & (0xFFFF_FFFF_FFFF_FF00 << (56 - 8 * s));
                self.cpu.set(rt, kept | value >> (8 * s));
            }
            28 => self.media(op),
            30 => {
                let value = self.read128(at & !15);
                self.cpu.set_quad(rt, value);
            }
            31 => self.write128(at & !15, self.cpu.gpr[rt]),
            32 => {
                let value = self.read8(at) as i8 as u64;
                self.cpu.set(rt, value);
            }
            33 => {
                let value = self.read16(at) as i16 as u64;
                self.cpu.set(rt, value);
            }
            34 => {
                let (s, old) = (at & 3, cpu.r32(rt));
                let value = self.read32(at & !3);
                let kept = old & (0x00FF_FFFF >> (8 * s));
                self.cpu.set32(rt, kept | value << (24 - 8 * s));
            }
            35 => {
                let value = self.read32(at);
                self.cpu.set32(rt, value);
            }
            36 => {
                let value = self.read8(at);
                self.cpu.set(rt, u64::from(value));
            }
            37 => {
                let value = self.read16(at);
                self.cpu.set(rt, u64::from(value));
            }
            38 => {
                let (s, old) = (at & 3, cpu.r(rt));
                let value = self.read32(at & !3);
                if s == 0 {
                    return self.cpu.set32(rt, value);
                }
                let kept = old as u32 & (0xFFFF_FF00 << (24 - 8 * s));
                let low = kept | value >> (8 * s);
                self.cpu.set(rt, old & !0xFFFF_FFFF | u64::from(low));
            }
            39 => {
                let value = self.read32(at);
                self.cpu.set(rt, u64::from(value));
            }
            40 => self.write8(at, self.cpu.r(rt) as u8),
            41 => self.write16(at, self.cpu.r(rt) as u16),
            42 => {
                let (s, value) = (at & 3, cpu.r32(rt));
                let old = self.read32(at & !3) & (0xFFFF_FF00 << (8 * s));
                self.write32(at & !3, old | value >> (24 - 8 * s));
            }
            43 => self.write32(at, self.cpu.r32(rt)),
            44 => {
                let (s, value) = (at & 7, cpu.r(rt));
                let old = self.read64(at & !7) & (0xFFFF_FFFF_FFFF_FF00 << (8 * s));
                self.write64(at & !7, old | value >> (56 - 8 * s));
            }
            45 => {
                let (s, value) = (at & 7, cpu.r(rt));
                let old = self.read64(at & !7) & (0x00FF_FFFF_FFFF_FFFF >> (56 - 8 * s));
                self.write64(at & !7, old | value << (8 * s));
            }
            46 => {
                let (s, value) = (at & 3, cpu.r32(rt));
                let old = self.read32(at & !3) & (0x00FF_FFFF >> (24 - 8 * s));
                self.write32(at & !3, old | value << (8 * s));
            }
            // cache, pref: nothing here keeps copies of memory.
            47 | 51 => {}
            49 => self.cpu.fpr[rt] = self.read32(at),
            54 => {
                let value = self.read128(at & !15).words();
                self.vu0.set_vector(rt, value);
            }
            55 => {
                let value = self.read64(at);
                self.cpu.set(rt, value);
            }
            57 => self.write32(at, self.cpu.fpr[rt]),
            62 => self.write128(at & !15, Quad::from_words(self.vu0.vf[rt])),
            63 => self.write64(at, self.cpu.r(rt)),
            _ => self.stray(code),
        }
    }

    fn special(&mut self, op: Op) {
        let cpu = &mut self.cpu;
        let (rs, rt, rd, sa) = (op.rs(), op.rt(), op.rd(), op.sa());
        let (s, t) = (cpu.r(rs), cpu.r(rt));
        let (s32, t32) = (s as u32, t as u32);
        match op.function() {
            0 => cpu.set32(rd, t32 << sa),
            2 => cpu.set32(rd, t32 >> sa),
            3 => cpu.set32(rd, (t32 as i32 >> sa) as u32),
            4 => cpu.set32(rd, t32 << (s & 31)),
            6 => cpu.set32(rd, t32 >> (s & 31)),
            7 => cpu.set32(rd, (t32 as i32 >> (s & 31)) as u32),
            10 if t == 0 => cpu.set(rd, s),
            11 if t != 0 => cpu.set(rd, s),
            10 | 11 | 15 => {}
            12 => self.syscall(),
            13 => self.breakpoint(op.0),
            16 => cpu.set(rd, cpu.hi.0[0]),
            17 => cpu.hi.0[0] = s,
            18 => cpu.set(rd, cpu.lo.0[0]),
            19 => cpu.lo.0[0] = s,
            20 => cpu.set(rd, t << (s & 63)),
            22 => cpu.set(rd, t >> (s & 63)),
            23 => cpu.set(rd, (t as i64 >> (s & 63)) as u64),
            24..=27 => self.multiply_unit(op, 0),
            32 | 33 => cpu.set32(rd, s32.wrapping_add(t32)),
            34 | 35 => cpu.set32(rd, s32.wrapping_sub(t32)),
            36 => cpu.set(rd, s & t),
            37 => cpu.set(rd, s | t),
            38 => cpu.set(rd, s ^ t),
            39 => cpu.set(rd, !(s | t)),
            40 => cpu.set(rd, u64::from(cpu.sa)),
            41 => cpu.sa = s32 & 15,
            42 => cpu.set(rd, u64::from((s as i64) < t as i64)),
            43 => cpu.set(rd, u64::from(s < t)),
            44 | 45 => cpu.set(rd, s.wrapping_add(t)),
            46 | 47 => cpu.set(rd, s.wrapping_sub(t)),
            // Traps: programs of discs only have them where the compiler checks for a
            // division by zero.
            48..=52 | 54 => {}
            56 => cpu.set(rd, t << sa),
            58 => cpu.set(rd, t >> sa),
            59 => cpu.set(rd, (t as i64 >> sa) as u64),
            60 => cpu.set(rd, t << (sa + 32)),
            62 => cpu.set(rd, t >> (sa + 32)),
            63 => cpu.set(rd, (t as i64 >> (sa + 32)) as u64),
            _ => self.stray(op.0),
        }
    }

    /// `mult`, `multu`, `div`, `divu` of one of the two multiply units.
    pub(super) fn multiply_unit(&mut self, op: Op, unit: usize) {
        let cpu = &mut self.cpu;
        let (s, t) = (cpu.r32(op.rs()), cpu.r32(op.rt()));
        let (low, high) = match op.function() {
            24 => {
                let product = i64::from(s as i32) * i64::from(t as i32);
                (product as u32, (product >> 32) as u32)
            }
            25 => {
                let product = u64::from(s) * u64::from(t);
                (product as u32, (product >> 32) as u32)
            }
            26 => divided(s, t),
            _ => match s.checked_div(t) {
                Some(quotient) => (quotient, s % t),
                None => (u32::MAX, s),
            },
        };
        cpu.lo.0[unit] = wide(low);
        cpu.hi.0[unit] = wide(high);
        if op.function() < 26 {
            cpu.set(op.rd(), wide(low));
        }
    }

    fn system(&mut self, op: Op) {
        match (op.rs(), op.function()) {
            (0, _) => {
                let value = match op.rd() {
                    9 => self.now() as u32,
                    number => self.cpu.cop0[number],
                };
                self.cpu.set32(op.rt(), value);
            }
            (4, _) => self.cpu.cop0[op.rd()] = self.cpu.r32(op.rt()),
            (16, 24) => self.return_from_exception(),
            (16, 56) => self.cpu.cop0[12] |= super::cpu::status::EIE,
            (16, 57) => self.cpu.cop0[12] &= !super::cpu::status::EIE,
            // The address translation is the one that the system sets up.
            (16, 1 | 2 | 6 | 8) => {}
            _ => self.stray(op.0),
        }
    }
}

/// Quotient and remainder as the processor gives them, also where there are none.
pub fn divided(s: u32, t: u32) -> (u32, u32) {
    let (a, b) = (s as i32, t as i32);
    if b == 0 {
        return (if a < 0 { 1 } else { u32::MAX }, s);
    }
    (a.wrapping_div(b) as u32, a.wrapping_rem(b) as u32)
}

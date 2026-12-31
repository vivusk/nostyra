//! Instructions that calculate with integers, and what each instruction is. They do what
//! `plain.rs` does.

use std::mem::offset_of;

use super::access::{Moved, QUEUES};
use super::block::{Cold, Translator};
use super::names::{r, Cond, Reg, AT, CPU, T, VALUE, ZR};
use crate::cpu::{sr, Cpu};
use crate::decode::control;
use crate::op::{kind as k, Op};

/// The place in the processor's state of a register that is not in the machine's.
fn system_at(kind: u8) -> usize {
    match kind {
        k::StsMach | k::StsDecMach | k::LdsMach | k::LdsIncMach => offset_of!(Cpu, mach),
        k::StsMacl | k::StsDecMacl | k::LdsMacl | k::LdsIncMacl => offset_of!(Cpu, macl),
        k::StsPr | k::StsDecPr | k::LdsPr | k::LdsIncPr => offset_of!(Cpu, pr),
        k::StsFpscr | k::StsDecFpscr => offset_of!(Cpu, fpscr),
        _ => offset_of!(Cpu, fpul),
    }
}

/// The same for control registers, but for `sr`, which is without T.
fn control_at(register: u32) -> usize {
    match register {
        control::SR => offset_of!(Cpu, sr),
        control::GBR => offset_of!(Cpu, gbr),
        control::VBR => offset_of!(Cpu, vbr),
        control::SSR => offset_of!(Cpu, ssr),
        control::SPC => offset_of!(Cpu, spc),
        control::SGR => offset_of!(Cpu, sgr),
        control::DBR => offset_of!(Cpu, dbr),
        bank => offset_of!(Cpu, other_bank) + (bank as usize & 7) * 4,
    }
}

impl Translator<'_> {
    /// An instruction that is no jump.
    pub(super) fn one(&mut self, op: Op) {
        let (n, m) = (op.n(), op.m());
        let (rn, rm) = (r(n), r(m));
        let number = op.number();
        // The address of the instruction, plus 4.
        let pc = self.pc.wrapping_add(4);
        match op.kind() {
            k::Nop | k::Ocb => {}

            k::MovImm => self.set(n, op.signed()),
            k::Mov => {
                self.asm.mov(rn, rm);
                self.known[n] = self.known[m];
            }
            k::MovA => {
                let base = pc & 0xFF_FFFC | self.pc & 0xFF00_0000;
                self.set(0, base.wrapping_add(number));
            }
            k::LoadPcL => {
                let place = (pc & !3).wrapping_add(number);
                match self.constant(place) {
                    Some(value) => self.set(n, value),
                    None => {
                        let at = super::access::Address::Known(place & 0xFF_FFFF | 0x0C00_0000);
                        self.load(op, at, Moved::Word(rn), |_| {});
                        self.forget([n]);
                    }
                }
            }
            k::LoadPcW => {
                let place = pc.wrapping_add(number);
                match self.constant(place) {
                    Some(word) => {
                        let value = word >> (8 * (place & 2)) as u16;
                        self.set(n, value as i16 as u32);
                    }
                    None => {
                        let at = super::access::Address::Known(place & 0xFF_FFFE | 0x0C00_0000);
                        self.load(op, at, Moved::Half(rn), |_| {});
                        self.forget([n]);
                    }
                }
            }
            k::AddImm => {
                self.asm.add_const(rn, rn, op.signed(), 0);
                self.known[n] = self.known[n].map(|value| value.wrapping_add(op.signed()));
            }
            k::Shll2 => self.shift_left(n, 2),
            k::Shll8 => self.shift_left(n, 8),
            k::Shll16 => self.shift_left(n, 16),

            k::LoadB..=k::LoadGbrL => self.any_load(op),
            k::StoreB..=k::StoreGbrL | k::MovCa => self.any_store(op),
            k::StsDecMach..=k::StsDecFpscr => {
                self.asm.ldr(VALUE, CPU, system_at(op.kind()));
                let at = self.at_before(n, 2);
                self.store(op, at, Moved::Word(VALUE), |this| this.asm.mov(rn, AT));
                self.moves(n, 4_u32.wrapping_neg());
            }
            k::LdsIncMach..=k::LdsIncFpul => {
                let at = self.at(n, 0);
                self.load(op, at, Moved::Word(VALUE), |this| {
                    this.asm.str(VALUE, CPU, system_at(op.kind()));
                    this.asm.add_const(rn, rn, 4, 0);
                });
                self.moves(n, 4);
            }
            k::StsMach..=k::StsFpscr => {
                self.asm.ldr(rn, CPU, system_at(op.kind()));
                self.forget([n]);
            }
            k::LdsMach..=k::LdsFpul => self.asm.str(rn, CPU, system_at(op.kind())),
            k::Stc => {
                self.load_control(rn, m as u32);
                self.forget([n]);
            }
            k::StcDec => {
                self.load_control(VALUE, m as u32);
                let at = self.at_before(n, 2);
                self.store(op, at, Moved::Word(VALUE), |this| this.asm.mov(rn, AT));
                self.moves(n, 4_u32.wrapping_neg());
            }
            k::Ldc => self.store_control(rn, m as u32),
            k::LdcInc => {
                let at = self.at(n, 0);
                self.load(op, at, Moved::Word(VALUE), |this| {
                    this.store_control(VALUE, m as u32);
                    this.asm.add_const(rn, rn, 4, 0);
                });
                self.moves(n, 4);
            }
            k::Pref => self.prefetch(op),
            k::Fldi0..=k::Fschg => self.with_numbers(op),
            _ => self.calculation(op),
        }
    }

    fn load_control(&mut self, to: Reg, register: u32) {
        self.asm.ldr(to, CPU, control_at(register));
        if register == control::SR {
            self.asm.orr(to, to, T);
        }
    }

    /// Not for SR: that ends a block.
    fn store_control(&mut self, mut from: Reg, register: u32) {
        if register == control::SSR {
            self.asm.and_const(VALUE, from, sr::ALL, 1);
            from = VALUE;
        }
        self.asm.str(from, CPU, control_at(register));
    }

    fn shift_left(&mut self, n: usize, by: u32) {
        self.asm.lsl_const(r(n), r(n), by);
        self.known[n] = self.known[n].map(|value| value << by);
    }

    /// A register that is an address has moved on.
    pub(super) fn moves(&mut self, n: usize, by: u32) {
        self.known[n] = self.known[n].map(|address| address.wrapping_add(by));
    }

    fn any_load(&mut self, op: Op) {
        let (n, m, number) = (op.n(), op.m(), op.number());
        let first = [
            k::LoadB,
            k::LoadIncB,
            k::LoadAtB,
            k::LoadIndexB,
            k::LoadGbrB,
        ];
        let of = |first: u8| op.kind().wrapping_sub(first);
        // The kinds come in rows of three.
        let row = first.map(of).into_iter().position(|by| by < 3).unwrap_or(0);
        let size = usize::from(of(first[row]));
        let to = if row == 4 || row == 2 && size != 2 {
            0
        } else {
            n
        };
        let moved = [Moved::Byte, Moved::Half, Moved::Word][size](r(to));
        let at = match row {
            2 => self.at(m, number),
            3 => self.at_index(m),
            4 => self.at_gbr(number),
            _ => self.at(m, 0),
        };
        let has_moved = row == 1 && n != m;
        self.load(op, at, moved, |this| {
            if has_moved {
                this.asm.add_const(r(m), r(m), 1 << size, 0);
            }
        });
        if has_moved {
            self.moves(m, 1 << size);
        }
        self.forget([to]);
    }

    fn any_store(&mut self, op: Op) {
        let (n, m, number) = (op.n(), op.m(), op.number());
        if op.kind() == k::MovCa {
            let at = self.at(n, 0);
            return self.store(op, at, Moved::Word(r(0)), |_| {});
        }
        let first = [
            k::StoreB,
            k::StoreDecB,
            k::StoreAtB,
            k::StoreIndexB,
            k::StoreGbrB,
        ];
        let of = |first: u8| op.kind().wrapping_sub(first);
        let row = first.map(of).into_iter().position(|by| by < 3).unwrap_or(0);
        let size = usize::from(of(first[row]));
        let is_short_at = row == 2 && size != 2;
        let from = if row == 4 || is_short_at { 0 } else { m };
        let moved = [Moved::Byte, Moved::Half, Moved::Word][size](r(from));
        let at = match row {
            1 => self.at_before(n, size),
            2 => self.at(if is_short_at { m } else { n }, number),
            3 => self.at_index(n),
            4 => self.at_gbr(number),
            _ => self.at(n, 0),
        };
        self.store(op, at, moved, |this| {
            if row == 1 {
                this.asm.mov(r(n), AT);
            }
        });
        if row == 1 {
            self.moves(n, (1_u32 << size).wrapping_neg());
        }
    }

    /// PREF sends a store queue away; elsewhere it does nothing.
    fn prefetch(&mut self, op: Op) {
        match self.known[op.n()] {
            Some(address) if address >> 26 == QUEUES => self.execute(op),
            Some(_) => {}
            None => {
                self.asm.lsr_const(0, r(op.n()), 26);
                self.asm.cmp_const(0, QUEUES, ZR);
                let hole = self.asm.b_if(Cond::Eq);
                self.rarely(vec![hole], op);
            }
        }
    }

    /// Where the interpreter has to run an instruction whose code is right before this.
    pub(super) fn rarely(&mut self, holes: Vec<super::names::Hole>, op: Op) {
        let mut order = self.order(op);
        order.done = self.asm.here();
        self.later(Cold::Rare { holes, order });
    }

    /// Everything else that has no address.
    fn calculation(&mut self, op: Op) {
        let (n, m) = (op.n(), op.m());
        let (rn, rm, r0) = (r(n), r(m), r(0));
        let number = op.number();
        let asm = &mut self.asm;
        let mut changed = Some(n);
        match op.kind() {
            k::MovT => asm.mov(rn, T),
            k::SwapB => {
                asm.ubfx(0, rm, 8, 8);
                asm.ubfiz(1, rm, 8, 8);
                asm.orr(0, 0, 1);
                asm.and_const(1, rm, 0xFFFF_0000, AT);
                asm.orr(rn, 0, 1);
            }
            k::SwapW => asm.ror_const(rn, rm, 16),
            k::Xtrct => {
                asm.lsl_const(0, rm, 16);
                asm.lsr_const(1, rn, 16);
                asm.orr(rn, 0, 1);
            }
            k::Add => asm.add(rn, rn, rm),
            k::Sub => asm.sub(rn, rn, rm),
            k::Neg => asm.sub(rn, ZR, rm),
            k::And => asm.and(rn, rn, rm),
            k::Or => asm.orr(rn, rn, rm),
            k::Xor => asm.eor(rn, rn, rm),
            k::Not => asm.orn(rn, ZR, rm),
            k::ExtsB => asm.sxtb_w(rn, rm),
            k::ExtsW => asm.sxth_w(rn, rm),
            k::ExtuB => asm.and_const(rn, rm, 0xFF, 0),
            k::ExtuW => asm.uxth(rn, rm),
            k::Shlr2 => asm.lsr_const(rn, rn, 2),
            k::Shlr8 => asm.lsr_const(rn, rn, 8),
            k::Shlr16 => asm.lsr_const(rn, rn, 16),
            k::AndImm | k::OrImm | k::XorImm => {
                match op.kind() {
                    k::AndImm => asm.and_const(r0, r0, number, 0),
                    k::OrImm => asm.orr_x_const(r0, r0, number.into(), 0),
                    _ => asm.eor_x_const(r0, r0, number.into(), 0),
                }
                changed = Some(0);
            }
            // With T as the 33rd bit.
            k::AddC => {
                asm.add_x(0, rn, rm);
                asm.add_x(0, 0, T);
                asm.mov(rn, 0);
                asm.lsr_x_const(T, 0, 32);
            }
            k::SubC => {
                asm.sub_x(0, rn, rm);
                asm.sub_x(0, 0, T);
                asm.mov(rn, 0);
                asm.lsr_x_const(T, 0, 63);
            }
            k::NegC => {
                asm.sub_x(0, ZR, rm);
                asm.sub_x(0, 0, T);
                asm.mov(rn, 0);
                asm.lsr_x_const(T, 0, 63);
            }
            // The sign of the sum is one that neither number has.
            k::AddV => {
                asm.add(0, rn, rm);
                asm.eor(1, 0, rn);
                asm.eor(T, 0, rm);
                asm.and(1, 1, T);
                asm.lsr_const(T, 1, 31);
                asm.mov(rn, 0);
            }
            k::SubV => {
                asm.sub(0, rn, rm);
                asm.eor(1, 0, rn);
                asm.eor(T, rn, rm);
                asm.and(1, 1, T);
                asm.lsr_const(T, 1, 31);
                asm.mov(rn, 0);
            }
            k::Shad | k::Shld => self.shift(op),
            k::MulL => {
                asm.mul(0, rn, rm);
                asm.str(0, CPU, offset_of!(Cpu, macl));
                changed = None;
            }
            k::MulsW | k::MuluW => {
                for (to, from) in [(0, rn), (1, rm)] {
                    if op.kind() == k::MulsW {
                        asm.sxth_w(to, from);
                    } else {
                        asm.uxth(to, from);
                    }
                }
                asm.mul(0, 0, 1);
                asm.str(0, CPU, offset_of!(Cpu, macl));
                changed = None;
            }
            k::DmulsL | k::DmuluL => {
                if op.kind() == k::DmulsL {
                    asm.smull(0, rn, rm);
                } else {
                    asm.umull(0, rn, rm);
                }
                asm.str(0, CPU, offset_of!(Cpu, macl));
                asm.lsr_x_const(0, 0, 32);
                asm.str(0, CPU, offset_of!(Cpu, mach));
                changed = None;
            }
            k::ClrMac => {
                asm.str(ZR, CPU, offset_of!(Cpu, mach));
                asm.str(ZR, CPU, offset_of!(Cpu, macl));
                changed = None;
            }
            k::ClrS | k::SetS => {
                asm.ldr(0, CPU, offset_of!(Cpu, sr));
                asm.and_const(0, 0, !sr::S, 1);
                if op.kind() == k::SetS {
                    asm.orr_run(0, 0, sr::S);
                }
                asm.str(0, CPU, offset_of!(Cpu, sr));
                changed = None;
            }
            _ => return self.flag(op),
        }
        self.forget(changed);
    }

    /// SHAD and SHLD: to the left, or to the right if the number is negative.
    fn shift(&mut self, op: Op) {
        let (rn, rm) = (r(op.n()), r(op.m()));
        let has_sign = op.kind() == k::Shad;
        let asm = &mut self.asm;
        match self.known[op.m()] {
            Some(by) if by as i32 >= 0 => asm.lsl_const(rn, rn, by & 31),
            Some(by) => {
                let by = 32 - (by & 31);
                match (has_sign, by) {
                    (true, _) => asm.asr_const(rn, rn, by.min(31)),
                    (false, 32) => asm.set(rn, 0),
                    _ => asm.lsr_const(rn, rn, by),
                }
            }
            None => {
                // One bit less than there is to go, then that bit: 32 of them are possible.
                asm.orn(1, ZR, rm);
                if has_sign {
                    asm.asr(1, rn, 1);
                    asm.asr_const(1, 1, 1);
                } else {
                    asm.lsr(1, rn, 1);
                    asm.lsr_const(1, 1, 1);
                }
                asm.lsl(0, rn, rm);
                asm.cmp_const(rm, 0, ZR);
                asm.csel(rn, 0, 1, Cond::Ge);
            }
        }
    }

    /// Instructions that change T.
    fn flag(&mut self, op: Op) {
        let (n, m) = (op.n(), op.m());
        let (rn, rm, r0) = (r(n), r(m), r(0));
        let asm = &mut self.asm;
        let mut compare = |cond| {
            asm.cmp(rn, rm);
            asm.cset(T, cond);
        };
        match op.kind() {
            k::CmpEq => return compare(Cond::Eq),
            k::CmpHs => return compare(Cond::Cs),
            k::CmpGe => return compare(Cond::Ge),
            k::CmpHi => return compare(Cond::Hi),
            k::CmpGt => return compare(Cond::Gt),
            _ => {}
        }
        let mut changed = Some(n);
        match op.kind() {
            k::ClrT => {
                asm.set(T, 0);
                changed = None;
            }
            k::SetT => {
                asm.set(T, 1);
                changed = None;
            }
            k::CmpEqImm => {
                let value = op.signed();
                if (value as i32) < 0 {
                    asm.add_const(0, r0, value.wrapping_neg(), 1);
                    asm.cmp_const(0, 0, ZR);
                } else {
                    asm.cmp_const(r0, value, ZR);
                }
                asm.cset(T, Cond::Eq);
                changed = None;
            }
            k::Div0U => {
                asm.ldr(0, CPU, offset_of!(Cpu, sr));
                asm.and_const(0, 0, !(sr::Q | sr::M), 1);
                asm.str(0, CPU, offset_of!(Cpu, sr));
                asm.set(T, 0);
                changed = None;
            }
            k::Div0S => {
                asm.ldr(0, CPU, offset_of!(Cpu, sr));
                asm.and_const(0, 0, !(sr::Q | sr::M), 1);
                asm.lsr_const(AT, rn, 31);
                asm.lsr_const(VALUE, rm, 31);
                asm.lsl_const(1, AT, sr::Q.trailing_zeros());
                asm.orr(0, 0, 1);
                asm.lsl_const(1, VALUE, sr::M.trailing_zeros());
                asm.orr(0, 0, 1);
                asm.str(0, CPU, offset_of!(Cpu, sr));
                asm.eor(T, AT, VALUE);
                changed = None;
            }
            k::CmpPz | k::CmpPl => {
                asm.cmp_const(rn, 0, ZR);
                let is_pz = op.kind() == k::CmpPz;
                asm.cset(T, if is_pz { Cond::Ge } else { Cond::Gt });
                changed = None;
            }
            k::Tst | k::TstImm => {
                if op.kind() == k::TstImm {
                    asm.and_const(0, r0, op.number(), 1);
                    asm.cmp_const(0, 0, ZR);
                } else if n == m {
                    asm.cmp_const(rn, 0, ZR);
                } else {
                    asm.and(0, rn, rm);
                    asm.cmp_const(0, 0, ZR);
                }
                asm.cset(T, Cond::Eq);
                changed = None;
            }
            // A byte is zero if it alone borrows from its highest bit.
            k::CmpStr => {
                asm.eor(0, rn, rm);
                asm.set(1, 0x0101_0101);
                asm.sub(1, 0, 1);
                asm.orn(0, ZR, 0);
                asm.and(0, 0, 1);
                asm.set(1, 0x8080_8080);
                asm.and(0, 0, 1);
                asm.cmp_const(0, 0, ZR);
                asm.cset(T, Cond::Ne);
                changed = None;
            }
            k::Dt => {
                asm.subs_const(rn, rn, 1);
                asm.cset(T, Cond::Eq);
            }
            k::Rotl => {
                asm.ror_const(rn, rn, 31);
                asm.and_const(T, rn, 1, 0);
            }
            k::Rotr => {
                asm.and_const(T, rn, 1, 0);
                asm.ror_const(rn, rn, 1);
            }
            k::Rotcl => {
                asm.lsr_const(0, rn, 31);
                asm.lsl_const(1, rn, 1);
                asm.orr(rn, 1, T);
                asm.mov(T, 0);
            }
            k::Rotcr => {
                asm.and_const(0, rn, 1, 1);
                asm.lsr_const(1, rn, 1);
                asm.lsl_const(T, T, 31);
                asm.orr(rn, 1, T);
                asm.mov(T, 0);
            }
            k::Shll => {
                asm.lsr_const(T, rn, 31);
                asm.lsl_const(rn, rn, 1);
            }
            k::Shlr | k::Shar => {
                asm.and_const(T, rn, 1, 0);
                if op.kind() == k::Shlr {
                    asm.lsr_const(rn, rn, 1);
                } else {
                    asm.asr_const(rn, rn, 1);
                }
            }
            _ => {
                self.execute(op);
                return self.forget([n, m]);
            }
        }
        self.forget(changed);
    }
}

//! Translates blocks of the vector units' programs, as `jit::plan` has laid them out.

use std::mem::offset_of;

use super::asm::{Asm, Cond, Lanes::Words, SP, ZR};
use super::calculate::{calculate, only_calculated, Names, Result, Second};
use super::flags::four_bits;
use super::integers::UNIT;
use super::stubs::{AT, VALUE, WEIGHTS_AT};
use super::unit_stubs::{
    integer, UnitStubs, BEFORE, CLIP, CLIP_WEIGHTS_AT, CODE, CYCLES, SPARE_AT, STATE, STATUS, TAKEN,
};
use super::vectors::{Home, Vectors, QUOTIENTS, V0, V1, V2, V3};
use crate::jit::plan::{End, Landing, Plan, Source, Step};
use crate::jit::units::{self, Exit, Programs};
use crate::vu::pair::{what, Word};
use crate::vu::run::LONGEST_RUN;
use crate::vu::{status, Registers, Vu};

/// Names of vector registers beside 0 to 31.
const ACC: u8 = 32;
pub const NUMBER: u8 = 33;
/// A register's old value, while a pair overwrites it.
pub const SPARE: u8 = 34;
const NAMES: Names = Names { vf: 0, acc: ACC };

fn home(key: u8) -> Home {
    let (base, at) = match key {
        ACC => (UNIT, offset_of!(Registers, acc)),
        NUMBER => (UNIT, offset_of!(Registers, i)),
        SPARE => (SP, SPARE_AT),
        key => (UNIT, offset_of!(Registers, vf) + usize::from(key) * 16),
    };
    Home {
        base,
        at: at as u32,
        single: key == NUMBER,
    }
}

pub struct UnitTranslator<'a> {
    pub asm: Asm,
    pub regs: Vectors,
    pub vu: &'a mut Vu,
    pub stubs: &'a UnitStubs,
    programs: &'a mut Programs,
    exits: &'a mut Vec<Exit>,
    at: usize,
    /// Q is surely a number in range.
    q_clean: bool,
    /// The register whose old value is in `SPARE`.
    pub moved: Option<usize>,
    /// Fields of the lower result that the upper one overwrites.
    pub hidden: (usize, u32),
    last_pc: u32,
}

impl<'a> UnitTranslator<'a> {
    pub fn new(
        vu: &'a mut Vu,
        stubs: &'a UnitStubs,
        programs: &'a mut Programs,
        exits: &'a mut Vec<Exit>,
        at: usize,
    ) -> Self {
        let last_pc = (vu.code.len() / 8 - 1) as u32;
        Self {
            asm: Asm::default(),
            regs: Vectors::new(home),
            vu,
            stubs,
            programs,
            exits,
            at,
            q_clean: false,
            moved: None,
            hidden: (0, 0),
            last_pc,
        }
    }

    pub fn block(mut self, plan: &Plan) -> Vec<u32> {
        if plan.end == End::Waiting {
            // The pair may be a branch itself, with a goal of its own.
            self.asm.ldr(0, STATE, units::GOAL * 4);
            self.asm.str(0, STATE, units::PLACE * 4);
        }
        for (i, step) in plan.steps.iter().enumerate() {
            self.regs.unpin();
            self.land(&step.lands);
            self.pair(i, step);
        }
        self.regs.unpin();
        self.land(&plan.last);
        self.regs.save_all(&mut self.asm);
        let cycles = plan.cycles;
        self.asm.add_const(CYCLES, CYCLES, cycles, VALUE);
        if plan.over {
            self.finish(plan);
            return self.asm.code;
        }
        let too_long = plan.looks_at_time.then(|| {
            self.asm.cmp_const(CYCLES, LONGEST_RUN, VALUE);
            self.asm.b_if(Cond::Hi)
        });
        self.keep_flags(plan);
        self.leave(plan);
        if let Some(hole) = too_long {
            self.asm.fill_here(hole);
            self.finish(plan);
        }
        self.asm.code
    }

    /// Goes to a place in the code memory.
    pub fn branch_to(&mut self, goal: usize, link: bool) {
        let here = self.at + self.asm.here();
        self.asm.b_by(goal as i64 - here as i64, link);
    }

    // ---- what shows late ----

    fn land(&mut self, lands: &Landing) {
        if lands.q {
            self.q_clean = true;
            let asm = &mut self.asm;
            asm.ins(QUOTIENTS, 0, QUOTIENTS, 1);
            asm.ldr(0, STATE, units::NEXT_FLAGS * 4);
            let both = status::INVALID | status::DIVIDED;
            asm.and_const(STATUS, STATUS, !both, VALUE);
            asm.orr(STATUS, STATUS, 0);
            asm.orr_x_shifted(STATUS, STATUS, 0, 6);
        }
        if lands.p {
            self.asm.ldr(0, STATE, units::NEXT_P * 4);
            self.asm.str(0, UNIT, offset_of!(Registers, p));
        }
        for source in &lands.macs {
            self.land_mac(*source);
        }
        if let Some(source) = lands.clip {
            self.asm.ldr(0, STATE, clip_place(source));
            self.asm.str(0, UNIT, offset_of!(Registers, clip));
        }
    }

    fn land_mac(&mut self, source: Source) {
        let asm = &mut self.asm;
        asm.ldr(0, STATE, mac_place(source));
        if self.vu.looks_at_mac {
            asm.str(0, UNIT, offset_of!(Registers, mac));
        }
        if self.vu.looks_at_status {
            asm.test_run(0, 0xF);
            asm.cset(1, Cond::Ne);
            asm.test_run(0, 0xF0);
            asm.cset(0, Cond::Ne);
            asm.orr_x_shifted(1, 1, 0, 1);
            asm.and_const(STATUS, STATUS, !3, VALUE);
            asm.orr(STATUS, STATUS, 1);
            asm.orr_x_shifted(STATUS, STATUS, 1, 6);
        }
    }

    /// Flags that show after the block go where the next one finds them.
    fn keep_flags(&mut self, plan: &Plan) {
        for (source, at) in &plan.macs {
            self.asm.ldr(0, STATE, mac_place(*source));
            let left = (at - plan.cycles) as usize;
            self.asm.str(0, STATE, (units::MACS + left) * 4);
        }
        for (source, at) in &plan.clips {
            self.asm.ldr(0, STATE, clip_place(*source));
            let left = (at - plan.cycles) as usize;
            self.asm.str(0, STATE, (units::CLIPS + left) * 4);
        }
    }

    // ---- the end of a block ----

    /// The program is over: everything under way arrives.
    fn finish(&mut self, plan: &Plan) {
        let all = Landing {
            q: plan.q_waits,
            p: plan.p_waits,
            macs: plan.macs.iter().map(|(source, _)| *source).collect(),
            clip: plan.clips.last().map(|(source, _)| *source),
        };
        self.land(&all);
        let after = self.after(plan);
        match plan.end {
            End::Next => self.asm.set(AT, after),
            End::Waiting => {
                self.waited_goal(after);
                self.asm.mov(AT, TAKEN);
            }
            End::Branch(i) => match self.goal(&plan.steps[i]) {
                Goal::Always(goal) => self.asm.set(AT, goal),
                Goal::Maybe(goal) => {
                    self.asm.set(AT, goal);
                    self.asm.set(VALUE, after);
                    self.asm.cmp_const(TAKEN, 0, ZR);
                    self.asm.csel(AT, AT, VALUE, Cond::Ne);
                }
                Goal::Register => self.asm.mov(AT, TAKEN),
            },
        }
        self.asm.str(AT, UNIT, offset_of!(Registers, pc));
        self.asm.set(AT, units::DONE as u32);
        self.branch_to(self.stubs.leave, false);
    }

    /// The pair behind the block.
    fn after(&self, plan: &Plan) -> u32 {
        let last = plan.steps.last().map_or(0, |step| step.pc);
        (last + 1) & self.last_pc
    }

    fn leave(&mut self, plan: &Plan) {
        let after = self.after(plan);
        match plan.end {
            End::Next => self.exit(plan, after),
            End::Waiting => {
                self.waited_goal(after);
                self.dispatch(plan);
            }
            End::Branch(i) => match self.goal(&plan.steps[i]) {
                Goal::Always(goal) => self.exit(plan, goal),
                Goal::Maybe(goal) => {
                    let taken = self.asm.cbnz(TAKEN);
                    self.exit(plan, after);
                    self.asm.fill_here(taken);
                    self.exit(plan, goal);
                }
                Goal::Register => self.dispatch(plan),
            },
        }
    }

    /// Where a branch before the block goes, or on behind the block, into `TAKEN`.
    fn waited_goal(&mut self, after: u32) {
        self.asm.ldr(TAKEN, STATE, units::PLACE * 4);
        self.asm.set(VALUE, after);
        self.asm.cmp_const(TAKEN, u32::MAX, AT);
        self.asm.csel(TAKEN, VALUE, TAKEN, Cond::Eq);
    }

    /// Goes on with the block at a known pair.
    fn exit(&mut self, plan: &Plan, pc: u32) {
        let key = plan.after(Some(self.vu.pair(pc)));
        let number = self.programs.number(&key, self.vu.code.len() / 8);
        let known = self.programs.tables[number][pc as usize] as usize / 4;
        let place = self.at + self.asm.here();
        if known != 0 {
            return self.branch_to(known, false);
        }
        self.asm.b_by(1, false);
        let exit = self.exits.len() as u64;
        self.exits.push(Exit { pc, key, place });
        self.asm.set_x(AT, exit << 32 | units::EXIT);
        self.branch_to(self.stubs.leave, false);
    }

    /// Goes on with the pair in `TAKEN`.
    fn dispatch(&mut self, plan: &Plan) {
        let key = plan.after(None);
        let number = self.programs.number(&key, self.vu.code.len() / 8);
        let table = self.programs.tables[number].as_ptr() as u64;
        self.asm.set_x(AT, table);
        self.asm.ldr_words(VALUE, AT, TAKEN);
        let unknown = self.asm.cbz(VALUE);
        self.asm.add_x(VALUE, CODE, VALUE);
        self.asm.br(VALUE);
        self.asm.fill_here(unknown);
        self.asm.str(TAKEN, STATE, units::PLACE * 4);
        self.asm.set_x(AT, (number as u64) << 32 | units::LOOKUP);
        self.branch_to(self.stubs.leave, false);
    }

    // ---- pairs ----

    fn pair(&mut self, i: usize, step: &Step) {
        let pair = &step.pair;
        let written = pair.integer_written;
        if step.keeps_before && written != 0 {
            let old = integer(written.trailing_zeros() as usize);
            self.asm.mov(BEFORE, old);
        }
        let [u0, u1, l0, l1] = pair.reads;
        let [upper, lower] = pair.writes;
        let (upper_reg, lower_reg) = (usize::from(upper.0), usize::from(lower.0));
        let uses = |list: [(u8, u8); 2], number: usize| {
            list.iter()
                .any(|(n, fields)| usize::from(*n) == number && *fields != 0)
        };
        self.moved = None;
        self.hidden = (0, 0);
        // Both read what was there before; the upper one writes last.
        let upper_first =
            pair.is(what::NUMBER | what::CLIPS) || lower.1 != 0 && uses([u0, u1], lower_reg);
        if !upper_first {
            self.lower(step);
            self.regs.unpin();
            return self.upper(i, step);
        }
        if upper.1 != 0 {
            if uses([l0, l1], upper_reg) {
                let old = self.regs.read(&mut self.asm, upper_reg as u8);
                let spare = self.regs.write(&mut self.asm, SPARE, 0);
                self.asm.mov_q(spare, old);
                self.moved = Some(upper_reg);
            }
            self.hidden = (upper_reg, u32::from(upper.1));
        }
        self.upper(i, step);
        self.regs.unpin();
        self.lower(step);
        self.regs.drop(SPARE);
    }

    fn upper(&mut self, i: usize, step: &Step) {
        let op = Word(step.pair.upper);
        if step.pair.is(what::CLIPS) {
            return self.clip(i, step, op);
        }
        let q_clean = self.q_clean;
        let regs = &mut self.regs;
        // The register for I has to be there before the calculation takes others.
        let uses_i = matches!(super::calculate::kind(op), Some((_, Second::I)));
        let i_reg = uses_i.then(|| {
            let reg = regs.read(&mut self.asm, NUMBER);
            (reg, regs.clean(NUMBER) & 1 != 0)
        });
        let mut scalar = |_: &mut Asm, second: Second| match second {
            Second::Q => (QUOTIENTS, q_clean),
            _ => i_reg.unwrap_or((QUOTIENTS, false)),
        };
        let result = calculate(&mut self.asm, regs, &NAMES, op, &mut scalar);
        if let (Some(result), true) = (result, step.keeps_mac) {
            self.mac(i, &result);
        }
    }

    /// Keeps the flags of a result until they show.
    fn mac(&mut self, i: usize, result: &Result) {
        let asm = &mut self.asm;
        let from = only_calculated(asm, result);
        asm.sshr(Words, V3, from, 31);
        four_bits(asm, 0, V3, WEIGHTS_AT);
        asm.fcmeq_zero(V3, from);
        four_bits(asm, 1, V3, WEIGHTS_AT);
        asm.orr_x_shifted(0, 1, 0, 4);
        asm.str(0, STATE, (units::OWN_MACS + i) * 4);
    }

    fn clip(&mut self, i: usize, step: &Step, op: Word) {
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        let s = regs.operand(asm, op.fs() as u8, 7, V0);
        let t = regs.operand(asm, op.ft() as u8, 8, V1);
        asm.dup(V1, t, 3);
        asm.fabs(V1, V1);
        asm.fcmgt(V2, s, V1);
        asm.neg_words(V1, V1);
        asm.fcmgt(V3, V1, s);
        asm.ldr_q(V1, SP, CLIP_WEIGHTS_AT);
        asm.and_q(V2, V2, V1);
        asm.and_q(V3, V3, V1);
        asm.shl(Words, V3, V3, 1);
        asm.orr_q(V2, V2, V3);
        asm.addv(V2, V2);
        asm.fmov_w_s(0, V2);
        asm.orr_x_shifted(CLIP, 0, CLIP, 6);
        asm.and_const(CLIP, CLIP, 0xFF_FFFF, VALUE);
        if step.keeps_clip {
            asm.str(CLIP, STATE, (units::OWN_CLIPS + i) * 4);
        }
    }

    // ---- branches ----

    /// Where a branch goes.
    pub fn goal(&self, step: &Step) -> Goal {
        let op = Word(step.pair.lower);
        let near = step.pc.wrapping_add(1).wrapping_add(op.near()) & self.last_pc;
        match op.0 >> 25 {
            0x20 | 0x21 => Goal::Always(near),
            0x24 | 0x25 => Goal::Register,
            _ => Goal::Maybe(near),
        }
    }

    /// Finds out whether a branch is taken, or where it goes, into `TAKEN`. `waits`: the
    /// delay slot is in the next block, which wants the goal in the state.
    pub fn branch(&mut self, step: &Step, waits: bool) {
        let op = Word(step.pair.lower);
        let old = |number: usize| {
            if step.sees_before >> number & 1 != 0 {
                BEFORE
            } else {
                integer(number)
            }
        };
        // The branch before may still need its own.
        let to = if waits { 1 } else { TAKEN };
        let (s, t) = (old(op.is()), old(op.it()));
        let asm = &mut self.asm;
        let cond = match op.0 >> 25 {
            0x24 | 0x25 => {
                asm.and_const(to, integer(op.is()), self.last_pc, VALUE);
                None
            }
            0x28 | 0x29 => {
                asm.cmp(s, t);
                Some(if op.0 >> 25 == 0x28 {
                    Cond::Eq
                } else {
                    Cond::Ne
                })
            }
            kind @ 0x2C..=0x2F => {
                asm.sxth(VALUE, s);
                asm.cmp_x_zero(VALUE);
                Some(match kind {
                    0x2C => Cond::Lt,
                    0x2D => Cond::Gt,
                    0x2E => Cond::Le,
                    _ => Cond::Ge,
                })
            }
            _ => None,
        };
        if let Some(cond) = cond {
            asm.cset(to, cond);
        }
        if matches!(op.0 >> 25, 0x21 | 0x25) && op.it() != 0 {
            asm.set(integer(op.it()), step.pc + 2);
        }
        if !waits {
            return;
        }
        match self.goal(step) {
            Goal::Always(goal) => self.asm.set(to, goal),
            Goal::Maybe(goal) => {
                self.asm.cmp_const(to, 0, ZR);
                self.asm.set(to, goal);
                self.asm.set(VALUE, u32::MAX);
                self.asm.csel(to, to, VALUE, Cond::Ne);
            }
            Goal::Register => {}
        }
        self.asm.str(to, STATE, units::GOAL * 4);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Goal {
    Always(u32),
    /// If the branch is taken.
    Maybe(u32),
    /// In a register.
    Register,
}

fn mac_place(source: Source) -> usize {
    4 * match source {
        Source::Old(n) => units::MACS + n as usize,
        Source::Step(i) => units::OWN_MACS + i,
    }
}

fn clip_place(source: Source) -> usize {
    4 * match source {
        Source::Old(n) => units::CLIPS + n as usize,
        Source::Step(i) => units::OWN_CLIPS + i,
    }
}

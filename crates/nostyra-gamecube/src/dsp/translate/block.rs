//! A block of the sound processor's program: registers, ways out, loops.

use std::mem::offset_of;

use super::super::core::{Core, Stack, PROGRAM_WORDS};
use super::{Places, LENT, LONGEST, SHORT};
use crate::jit::wasm::asm::{op, Access, Asm, Hint, Kind, Local, CPU as CORE, PC, SLICE as LEFT};

/// Registers with a local variable each: first those of 16 bits, by their numbers.
pub(super) const IX: usize = 4;
pub(super) const WR: usize = 8;
pub(super) const AX_LOW: usize = 12;
pub(super) const AX_HIGH: usize = 14;
pub(super) const PAGE: usize = 16;
pub(super) const MODES: usize = 17;
pub(super) const PRODUCT_M2: usize = 18;
/// One byte each.
pub(super) const CARRY: usize = 19;
pub(super) const OVERFLOW: usize = 20;
/// 64 bits each.
pub(super) const AC: usize = 21;
pub(super) const PRODUCT: usize = 23;
pub(super) const RESULT: usize = 24;
pub(super) const RESULT_WIDE: usize = 25;
const REGISTERS: usize = 26;

fn place(register: usize) -> usize {
    let words = |field: usize, first: usize| field + 2 * (register - first);
    match register {
        0..IX => words(offset_of!(Core, ar), 0),
        IX..WR => words(offset_of!(Core, ix), IX),
        WR..AX_LOW => words(offset_of!(Core, wr), WR),
        AX_LOW..AX_HIGH => words(offset_of!(Core, ax_low), AX_LOW),
        AX_HIGH..PAGE => words(offset_of!(Core, ax_high), AX_HIGH),
        PAGE => offset_of!(Core, page),
        MODES => offset_of!(Core, modes),
        PRODUCT_M2 => offset_of!(Core, product_m2),
        CARRY => offset_of!(Core, carry),
        OVERFLOW => offset_of!(Core, overflow),
        AC..PRODUCT => offset_of!(Core, ac) + 8 * (register - AC),
        PRODUCT => offset_of!(Core, product),
        RESULT => offset_of!(Core, result),
        _ => offset_of!(Core, result_wide),
    }
}

fn accesses(register: usize) -> (Access, Access) {
    match register {
        0..CARRY => (Access::I32Load16, Access::I32Store16),
        CARRY | OVERFLOW => (Access::I32Load8, Access::I32Store8),
        _ => (Access::I64Load, Access::I64Store),
    }
}

/// The small stacks, by the numbers of their registers.
pub(super) const CALLS: usize = 12;
pub(super) const LOOP_ENDS: usize = 14;
pub(super) const LOOP_COUNTS: usize = 15;

fn stack(number: usize) -> usize {
    match number {
        CALLS => offset_of!(Core, calls),
        13 => offset_of!(Core, values),
        LOOP_ENDS => offset_of!(Core, loop_ends),
        _ => offset_of!(Core, loop_counts),
    }
}

#[derive(Clone, Copy)]
pub(super) enum Goal {
    Known(u16),
    /// The variable `PC` has it.
    Counter,
}

/// What is known of a block after it was translated once.
#[derive(Clone, Copy)]
struct Plan {
    /// Registers, as bits.
    used: u32,
    changed: u32,
    cycles: u32,
    repeats: bool,
}

/// Variables that nothing keeps for longer than an instruction.
#[derive(Clone, Copy)]
pub(super) struct Spare {
    pub a: Local,
    pub b: Local,
    pub c: Local,
    pub word: Local,
    pub other: Local,
    /// Addresses and words of memory accesses.
    pub at: [Local; 2],
    pub loaded: [Local; 2],
    /// Rounds of a repeated instruction.
    pub rounds: Local,
}

pub struct Block<'a> {
    pub(super) asm: Asm,
    pub(super) places: &'a Places,
    pub(super) program: &'a [u16; PROGRAM_WORDS],
    ends: &'a [bool; PROGRAM_WORDS],
    /// The function in this module that is the block at an address.
    inside: &'a dyn Fn(u16) -> Option<u32>,
    start: u16,
    /// The present instruction, and the word after what was fetched.
    pub(super) at: u16,
    pub(super) pc: u16,
    /// Cycles up to and with the present instruction.
    pub(super) cycles: u32,
    locals: [Option<Local>; REGISTERS],
    used: u32,
    changed: u32,
    repeats: bool,
    plan: Option<Plan>,
    /// How deep the block's own loop is, if there is one.
    round: Option<u32>,
    /// Mode bits that the block set or cleared itself: which, and what they are.
    pub(super) known_modes: (u16, u16),
    pub(super) spare: Spare,
    /// Writes to memory that `changes` does not count yet.
    pub(super) writes: Local,
    /// A device wants the console to look at things after this instruction.
    pub(super) stop: Local,
    /// The present instruction stands in a loop of its own.
    pub(super) round_of_one: bool,
    /// The present instruction began a loop: its own words are not the loop's end.
    pub(super) just_started: bool,
}

/// Ends a function: the processor goes on at `PC`.
pub fn leave(asm: &mut Asm, why: u32) {
    asm.get(CORE);
    asm.get(LEFT);
    asm.access(Access::I32Store, offset_of!(Core, left) as u32, true);
    asm.get(CORE);
    asm.get(PC);
    asm.access(Access::I32Store16, offset_of!(Core, pc) as u32, true);
    asm.i32(why);
    asm.op(op::RETURN);
}

impl<'a> Block<'a> {
    pub fn translated(
        places: &'a Places,
        program: &'a [u16; PROGRAM_WORDS],
        ends: &'a [bool; PROGRAM_WORDS],
        inside: &'a dyn Fn(u16) -> Option<u32>,
        start: u16,
    ) -> Asm {
        let once = |plan| {
            let mut block = Self::new(places, program, ends, inside, start, plan);
            block.write();
            block
        };
        let first = once(None);
        let plan = Plan {
            used: first.used,
            changed: first.changed,
            cycles: first.cycles,
            repeats: first.repeats,
        };
        once(Some(plan)).asm
    }

    fn new(
        places: &'a Places,
        program: &'a [u16; PROGRAM_WORDS],
        ends: &'a [bool; PROGRAM_WORDS],
        inside: &'a dyn Fn(u16) -> Option<u32>,
        start: u16,
        plan: Option<Plan>,
    ) -> Self {
        let mut asm = Asm::default();
        let mut words: [Local; 9] = [0; 9];
        for word in &mut words {
            *word = asm.local(Kind::I32);
        }
        let [word, other, at, second_at, loaded, second_loaded, rounds, writes, stop] = words;
        let spare = Spare {
            a: asm.local(Kind::I64),
            b: asm.local(Kind::I64),
            c: asm.local(Kind::I64),
            word,
            other,
            at: [at, second_at],
            loaded: [loaded, second_loaded],
            rounds,
        };
        Self {
            asm,
            places,
            program,
            ends,
            inside,
            start,
            at: start,
            pc: start,
            cycles: 0,
            locals: [None; REGISTERS],
            used: 0,
            changed: 0,
            repeats: false,
            plan,
            round: None,
            known_modes: (0, 0),
            spare,
            writes,
            stop,
            round_of_one: false,
            just_started: false,
        }
    }

    fn write(&mut self) {
        if let Some(plan) = self.plan {
            self.asm.get(LEFT);
            self.asm.with(plan.cycles, op::I32_LT_S);
            self.asm.if_(Hint::Seldom, None);
            self.asm.i32(self.start.into());
            self.asm.set(PC);
            leave(&mut self.asm, SHORT);
            self.asm.end();
            // Those that only change, too: some change in a part that may not run.
            for register in bits(plan.used | plan.changed) {
                let local = self.local(register);
                self.asm.get(CORE);
                let load = accesses(register).0;
                self.asm.access(load, place(register) as u32, true);
                self.asm.set(local);
            }
            if plan.repeats {
                self.asm.loop_();
                self.round = Some(self.asm.depth);
            }
        }
        let mut goes_on = true;
        for _ in 0..LONGEST {
            if usize::from(self.pc) >= PROGRAM_WORDS {
                break;
            }
            self.at = self.pc;
            let code = self.fetch();
            self.cycles += 1;
            goes_on = self.instruction(code);
            if !goes_on {
                break;
            }
        }
        if goes_on {
            self.exit(Goal::Known(self.pc), 0);
        }
        if self.round.is_some() {
            self.asm.end();
        }
        // Every way through ended before.
        self.asm.op(0);
    }

    pub(super) fn fetch(&mut self) -> u16 {
        let word = self.word_at(self.pc);
        self.pc = self.pc.wrapping_add(1);
        word
    }

    pub(super) fn word_at(&self, at: u16) -> u16 {
        self.program.get(usize::from(at)).copied().unwrap_or(0)
    }

    // Registers.

    fn local(&mut self, register: usize) -> Local {
        let kind = if register < AC { Kind::I32 } else { Kind::I64 };
        *self.locals[register].get_or_insert_with(|| self.asm.local(kind))
    }

    pub(super) fn get(&mut self, register: usize) {
        let local = self.local(register);
        self.used |= 1 << register;
        self.asm.get(local);
    }

    pub(super) fn set(&mut self, register: usize) {
        let local = self.local(register);
        self.changed |= 1 << register;
        self.asm.set(local);
    }

    fn store_changed(&mut self) {
        let changed = self.plan.map_or(0, |plan| plan.changed);
        // In the first round what comes later has not changed yet.
        let changed = if self.round.is_some() {
            changed
        } else {
            changed & self.changed
        };
        for register in bits(changed) {
            let local = self.local(register);
            self.asm.get(CORE);
            self.asm.get(local);
            let store = accesses(register).1;
            self.asm.access(store, place(register) as u32, true);
        }
        let changes = offset_of!(Core, changes) as u32;
        self.asm.get(CORE);
        self.asm.get(CORE);
        self.asm.access(Access::I64Load, changes, true);
        self.asm.get(self.writes);
        self.asm.ops(&[op::I64_EXTEND_U, op::I64_ADD]);
        self.asm.access(Access::I64Store, changes, true);
    }

    // The small stacks stay in memory.

    fn depth(&mut self, number: usize) {
        self.asm.get(CORE);
        let at = stack(number) + offset_of!(Stack, depth);
        self.asm.access(Access::I32Load8, at as u32, true);
    }

    fn set_depth(&mut self, number: usize, value: Local) {
        self.asm.get(CORE);
        self.asm.get(value);
        let at = stack(number) + offset_of!(Stack, depth);
        self.asm.access(Access::I32Store8, at as u32, true);
    }

    /// Puts on the stack what the top's address counts from.
    fn top_base(&mut self, number: usize) {
        self.depth(number);
        self.asm.with(1, op::I32_SUB);
        self.asm.with(7, op::I32_AND);
        self.asm.with(1, op::I32_SHL);
        self.asm.get(CORE);
        self.asm.op(op::I32_ADD);
    }

    fn words(number: usize) -> u32 {
        (stack(number) + offset_of!(Stack, words)) as u32
    }

    fn top(&mut self, number: usize) {
        self.top_base(number);
        let words = Self::words(number);
        self.asm.access(Access::I32Load16, words, true);
    }

    pub(super) fn drop_top(&mut self, number: usize) {
        let word = self.spare.word;
        self.depth(number);
        self.asm.tee(word);
        self.asm.get(word);
        self.asm.with(0, op::I32_NE);
        self.asm.op(op::I32_SUB);
        self.asm.set(word);
        self.set_depth(number, word);
    }

    /// The top goes from its stack to WebAssembly's.
    pub(super) fn pop(&mut self, number: usize) {
        self.top(number);
        self.drop_top(number);
    }

    pub(super) fn push(&mut self, number: usize, value: impl FnOnce(&mut Self)) {
        let word = self.spare.word;
        self.depth(number);
        self.asm.with(7, op::I32_AND);
        self.asm.with(1, op::I32_SHL);
        self.asm.get(CORE);
        self.asm.op(op::I32_ADD);
        value(self);
        let words = Self::words(number);
        self.asm.access(Access::I32Store16, words, true);
        self.depth(number);
        self.asm.tee(word);
        self.asm.get(word);
        self.asm.with(8, op::I32_LT_U);
        self.asm.op(op::I32_ADD);
        self.asm.set(word);
        self.set_depth(number, word);
    }

    // Ways out.

    /// The interpreter runs the present instruction, of which nothing was done yet.
    pub(super) fn lend(&mut self) {
        self.cycles -= 1;
        self.exit(Goal::Known(self.at), LENT);
    }

    /// Leaves the block, which may be inside an `if`. Without a reason it goes to the next
    /// one by itself.
    pub(super) fn exit(&mut self, goal: Goal, why: u32) {
        self.leave_for(goal, why, false);
    }

    /// Leaves the block, and lets the console look at things.
    pub(super) fn end_here(&mut self, goal: Goal) {
        self.leave_for(goal, 0, true);
    }

    fn leave_for(&mut self, goal: Goal, why: u32, stops: bool) {
        let goes_on = why == 0 && !stops;
        self.asm.get(LEFT);
        self.asm.with(self.cycles, op::I32_SUB);
        self.asm.set(LEFT);
        if goes_on && matches!(goal, Goal::Known(goal) if goal == self.start) {
            self.repeats = true;
            if let (Some(depth), Some(plan)) = (self.round, self.plan) {
                self.asm.get(LEFT);
                self.asm.with(plan.cycles, op::I32_GE_S);
                self.asm.if_(Hint::Often, None);
                self.asm.br(depth);
                self.asm.end();
            }
        }
        self.store_changed();
        if let Goal::Known(goal) = goal {
            self.asm.i32(goal.into());
            self.asm.set(PC);
        }
        if goes_on {
            self.go_to(goal);
        }
        leave(&mut self.asm, why);
    }

    /// Goes to the block at `PC`. What does not exist has the number 0, which leaves.
    fn go_to(&mut self, goal: Goal) {
        let table = self.places.table;
        if let Goal::Known(goal) = goal {
            if usize::from(goal) >= PROGRAM_WORDS {
                return;
            }
        } else {
            self.asm.get(PC);
            self.asm.with(PROGRAM_WORDS as u32, op::I32_LT_U);
            self.asm.if_(Hint::Often, None);
        }
        for local in [CORE, LEFT, PC] {
            self.asm.get(local);
        }
        match goal {
            Goal::Known(goal) => {
                if let Some(function) = (self.inside)(goal) {
                    return self.asm.go(function);
                }
                self.asm.i32(0);
                let place = table + u32::from(goal) * 4;
                self.asm.access(Access::I32Load, place, true);
                self.asm.go_indirect();
            }
            Goal::Counter => {
                self.asm.get(PC);
                self.asm.with(2, op::I32_SHL);
                self.asm.access(Access::I32Load, table, true);
                self.asm.go_indirect();
                self.asm.end();
            }
        }
    }

    /// The program goes on at `next` without a jump, and leaves this block.
    pub(super) fn fall_to(&mut self, next: u16) {
        self.look_for_loop_end(next);
        self.exit(Goal::Known(next), 0);
    }

    /// The program reached `next` without a jump: a loop may end before it.
    pub(super) fn look_for_loop_end(&mut self, next: u16) {
        let last = next.wrapping_sub(1);
        if !self.ends.get(usize::from(last)).copied().unwrap_or(false) {
            return;
        }
        let word = self.spare.word;
        self.depth(LOOP_ENDS);
        self.asm.with(0, op::I32_NE);
        self.top(LOOP_ENDS);
        self.asm.with(last.into(), op::I32_EQ);
        self.asm.op(op::I32_AND);
        self.asm.if_(Hint::None, None);
        self.top(LOOP_COUNTS);
        self.asm.with(1, op::I32_SUB);
        self.asm.with(0xFFFF, op::I32_AND);
        self.asm.tee(word);
        self.asm.if_(Hint::Often, None);
        self.top_base(LOOP_COUNTS);
        self.asm.get(word);
        let counts = Self::words(LOOP_COUNTS);
        self.asm.access(Access::I32Store16, counts, true);
        self.top(CALLS);
        self.asm.tee(PC);
        self.asm.with(self.start.into(), op::I32_EQ);
        self.asm.if_(Hint::Often, None);
        self.exit(Goal::Known(self.start), 0);
        self.asm.end();
        self.exit(Goal::Counter, 0);
        self.asm.end();
        for number in [CALLS, LOOP_ENDS, LOOP_COUNTS] {
            self.drop_top(number);
        }
        self.asm.end();
    }
}

fn bits(set: u32) -> impl Iterator<Item = usize> {
    (0..REGISTERS).filter(move |i| set >> i & 1 != 0)
}

//! Translates a block of the console's code. What is rare is left to the interpreter.
//!
//! Registers of the console are local variables while a block runs. The engine finds real
//! registers for them, so nothing has to be given up in the middle.

use std::mem::offset_of;

use super::asm::{op, Access, Asm, Hint, Kind, Local, CPU, PC, SLICE};
use super::bridge::Calls;
use super::conditions::Compare;
use super::{REFUSED, STALE, WAITS};
use crate::blocks::{ends_block, LONGEST};
use crate::console::{Console, CYCLES_PER_INSTRUCTION};
use crate::cpu::{msr, Cpu};
use crate::interp::needs_fpu;
use crate::jit::{entries, entry, MORE_BIT, WITHIN};
use crate::model::Model;

/// The handlers of exceptions lie below.
const HANDLERS: u32 = 0x3000;

/// Registers of 32 bits with a local variable each: the integer registers, then these.
pub(super) const LR: usize = 32;
pub(super) const CTR: usize = 33;
/// The carry, one byte in the console's state.
pub(super) const CA: usize = 34;
const WORDS: usize = 35;

/// Where things are in the core's memory, and the functions to call.
pub struct Places {
    pub ram: u32,
    pub cache: u32,
    /// Numbers of the blocks' functions, by address.
    pub table: u32,
    pub calls: Calls,
}

#[derive(Clone, Copy)]
pub(super) enum Goal {
    Known(u32),
    /// A field of the processor's state.
    Field(usize),
    /// The link or count register.
    Word(usize),
}

/// A register of the console.
#[derive(Clone, Copy, Default)]
struct Held {
    local: Option<Local>,
    /// The variable has the value.
    held: bool,
    /// The console's state does not.
    dirty: bool,
}

/// Registers that a block uses, as sets of bits: words, then floating point.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Used {
    words: u64,
    floats: u32,
    changed_words: u64,
    changed_floats: u32,
}

pub struct Translator<'a> {
    pub(super) asm: Asm,
    pub(super) console: &'a Console,
    pub(super) places: &'a Places,
    /// The function in this module that is the block at an address.
    inside: &'a dyn Fn(u32) -> Option<u32>,
    start: u32,
    pub(super) pc: u32,
    /// Instructions up to and with the present one.
    count: u32,
    words: [Held; WORDS],
    floats: [Held; 32],
    /// Registers whose two numbers are surely singles, as bits.
    pub(super) singles: u32,
    used: Used,
    /// Comparisons that condition fields do not have yet, and that the status register of
    /// the floating-point unit does not.
    pub(super) fields: [Option<Compare>; 8],
    pub(super) status: Option<Compare>,
    /// Variables for what comparisons compared, by field.
    pub(super) compared: [[Option<Local>; 4]; 8],
    /// Formats of quantized numbers that this block has looked at, as bits.
    pub(super) formats_checked: u32,
    /// The block branches to itself.
    repeats: bool,
    /// The registers that stay in variables from round to round, and the depth inside.
    kept: Option<(Used, u32)>,
    pub(super) spare: Spare,
    /// Where `place` counts from, for the present load or store.
    pub(super) base: u32,
    /// The present store may go into the gather pipe.
    pub(super) gathers: bool,
}

/// Variables that nothing keeps for longer than an instruction.
#[derive(Clone, Copy)]
pub(super) struct Spare {
    pub at: Local,
    pub place: Local,
    pub word: Local,
    pub other: Local,
    pub gathered: Local,
    pub long: Local,
    pub double: Local,
    pub pair: Local,
}

/// What a block became.
pub struct Translated {
    pub asm: Asm,
    /// Instructions of the console in it.
    pub length: u32,
}

fn word(number: usize) -> usize {
    match number {
        LR => offset_of!(Cpu, lr),
        CTR => offset_of!(Cpu, ctr),
        CA => offset_of!(Cpu, ca),
        _ => offset_of!(Cpu, gpr) + 4 * number,
    }
}

fn ps(number: usize) -> usize {
    offset_of!(Cpu, ps) + 16 * number
}

/// The block at the console's program counter, or nothing outside memory.
pub fn block(
    console: &Console,
    places: &Places,
    inside: &dyn Fn(u32) -> Option<u32>,
    pc: u32,
) -> Option<Translated> {
    let first = Translator::new(console, places, inside, pc, None).block()?;
    if !first.repeats {
        return Some(first.translated());
    }
    // Once more, now that it is known what the loop uses.
    let used = first.used;
    let second = Translator::new(console, places, inside, pc, Some(used)).block()?;
    Some(second.translated())
}

/// Ends a function: the console goes on at `PC`.
pub(super) fn leave(asm: &mut Asm, why: u32) {
    for (local, place) in [(SLICE, offset_of!(Cpu, slice)), (PC, offset_of!(Cpu, pc))] {
        asm.get(CPU);
        asm.get(local);
        asm.access(Access::I32Store, place as u32, true);
    }
    asm.i32(why);
    asm.op(op::RETURN);
}

impl<'a> Translator<'a> {
    fn new(
        console: &'a Console,
        places: &'a Places,
        inside: &'a dyn Fn(u32) -> Option<u32>,
        start: u32,
        kept: Option<Used>,
    ) -> Self {
        let mut asm = Asm::default();
        let spare = Spare {
            at: asm.local(Kind::I32),
            place: asm.local(Kind::I32),
            word: asm.local(Kind::I32),
            other: asm.local(Kind::I32),
            gathered: asm.local(Kind::I32),
            long: asm.local(Kind::I64),
            double: asm.local(Kind::F64),
            pair: asm.local(Kind::V128),
        };
        Self {
            asm,
            console,
            places,
            inside,
            start,
            pc: start,
            count: 0,
            words: [Held::default(); WORDS],
            floats: [Held::default(); 32],
            singles: 0,
            used: Used::default(),
            fields: [None; 8],
            status: None,
            compared: [[None; 4]; 8],
            formats_checked: 0,
            repeats: false,
            kept: kept.map(|used| (used, 0)),
            spare,
            base: places.ram,
            gathers: false,
        }
    }

    fn translated(self) -> Translated {
        Translated {
            asm: self.asm,
            length: self.count,
        }
    }

    fn block(mut self) -> Option<Self> {
        self.console.code_at(self.start)?;
        self.check_handler();
        self.check_fpu();
        if let Some((used, _)) = self.kept {
            self.begin_rounds(used);
        }
        loop {
            let Some(code) = self.console.code_at(self.pc) else {
                self.exit(Goal::Known(self.pc), self.cycles());
                break;
            };
            self.count += 1;
            let ends = ends_block(code);
            self.instruction(code, ends);
            self.pc = self.pc.wrapping_add(4);
            if ends {
                break;
            }
            if self.count == LONGEST {
                self.exit(Goal::Known(self.pc), self.cycles());
                break;
            }
        }
        if self.kept.is_some() {
            self.asm.end();
        }
        // Every way through ended before.
        self.asm.op(0);
        Some(self)
    }

    /// Games may replace the handlers of exceptions without telling the caches. The first
    /// word of a handler is looked at each time.
    fn check_handler(&mut self) {
        let at = self.start & 0x3FFF_FFFF;
        let Some(word) = self.console.code_at(self.start).filter(|_| at < HANDLERS) else {
            return;
        };
        self.asm.i32(at);
        self.asm.access(Access::I32Load, self.places.ram, false);
        self.asm.with(word.swap_bytes(), op::I32_NE);
        self.refuse(STALE);
    }

    /// Without the floating-point unit the interpreter does the whole block. Nothing in a
    /// block turns it on or off.
    fn check_fpu(&mut self) {
        let codes = (self.start..)
            .step_by(4)
            .map_while(|pc| self.console.code_at(pc));
        let mut over = false;
        let mut block = codes.take(LONGEST as usize).take_while(|&code| {
            let inside = !over;
            over = ends_block(code);
            inside
        });
        if !block.any(needs_fpu) {
            return;
        }
        self.load_field(Access::I32Load, offset_of!(Cpu, msr));
        self.asm.with(msr::FP, op::I32_AND);
        self.asm.op(op::I32_EQZ);
        self.refuse(REFUSED);
    }

    /// Goes back at the block's start if the number on the stack is not 0.
    fn refuse(&mut self, why: u32) {
        self.asm.if_(Hint::Seldom, None);
        self.asm.i32(self.start);
        self.asm.set(PC);
        leave(&mut self.asm, why);
        self.asm.end();
    }

    pub(super) fn cycles(&self) -> u32 {
        self.count * CYCLES_PER_INSTRUCTION as u32
    }

    // Fields of the console's state.

    pub(super) fn load_field(&mut self, what: Access, offset: usize) {
        self.asm.get(CPU);
        self.asm.access(what, offset as u32, true);
    }

    /// Writes what `value` leaves on the stack.
    pub(super) fn store_field(
        &mut self,
        what: Access,
        offset: usize,
        value: impl FnOnce(&mut Self),
    ) {
        self.asm.get(CPU);
        value(self);
        self.asm.access(what, offset as u32, true);
    }

    // Registers. Those that an instruction needs are loaded before it branches: code
    // inside an `if` must not change what the translator knows.

    /// Makes sure that the register is in its variable.
    pub(super) fn hold(&mut self, number: usize) -> Local {
        let local = self.word_local(number);
        if !self.words[number].held {
            self.words[number].held = true;
            self.load_word(number);
        }
        self.used.words |= 1 << number;
        local
    }

    fn word_local(&mut self, number: usize) -> Local {
        *self.words[number]
            .local
            .get_or_insert_with(|| self.asm.local(Kind::I32))
    }

    fn load_word(&mut self, number: usize) {
        let what = if number == CA {
            Access::I32Load8
        } else {
            Access::I32Load
        };
        let local = self.word_local(number);
        self.load_field(what, word(number));
        self.asm.set(local);
    }

    /// Puts the register's value on the stack.
    pub(super) fn read(&mut self, number: usize) {
        let local = self.hold(number);
        self.asm.get(local);
    }

    /// Takes the register's new value from the stack.
    pub(super) fn write(&mut self, number: usize) {
        let local = self.word_local(number);
        self.asm.set(local);
        self.note_written(number);
    }

    pub(super) fn note_written(&mut self, number: usize) {
        self.words[number].held = true;
        self.words[number].dirty = true;
        self.used.words |= 1 << number;
        self.used.changed_words |= 1 << number;
    }

    fn float_local(&mut self, number: usize) -> Local {
        *self.floats[number]
            .local
            .get_or_insert_with(|| self.asm.local(Kind::V128))
    }

    fn load_float(&mut self, number: usize) {
        let local = self.float_local(number);
        self.load_field(Access::V128Load, ps(number));
        self.asm.set(local);
    }

    pub(super) fn hold_float(&mut self, number: usize) -> Local {
        let local = self.float_local(number);
        if !self.floats[number].held {
            self.floats[number].held = true;
            self.load_float(number);
        }
        self.used.floats |= 1 << number;
        local
    }

    pub(super) fn read_pair(&mut self, number: usize) {
        let local = self.hold_float(number);
        self.asm.get(local);
    }

    /// The first number of a pair.
    pub(super) fn read_first(&mut self, number: usize) {
        self.read_pair(number);
        self.asm.lane(super::asm::simd::F64X2_EXTRACT, 0);
    }

    /// Takes a register's new pair from the stack. `single` if both numbers are singles.
    pub(super) fn write_pair(&mut self, number: usize, single: bool) {
        let local = self.float_local(number);
        self.asm.set(local);
        self.floats[number].held = true;
        self.floats[number].dirty = true;
        self.singles = self.singles & !(1 << number) | u32::from(single) << number;
        self.used.floats |= 1 << number;
        self.used.changed_floats |= 1 << number;
    }

    pub(super) fn single(&self, number: usize) -> bool {
        self.singles >> number & 1 != 0
    }

    /// Writes everything to the console's state that it does not have.
    fn store_changed(&mut self) {
        for number in 0..WORDS {
            if self.words[number].dirty {
                self.store_word(number);
            }
        }
        for number in 0..32 {
            if self.floats[number].dirty {
                self.store_float(number);
            }
        }
        self.store_conditions();
    }

    fn store_word(&mut self, number: usize) {
        let local = self.word_local(number);
        let what = if number == CA {
            Access::I32Store8
        } else {
            Access::I32Store
        };
        self.store_field(what, word(number), |t| t.asm.get(local));
    }

    fn store_float(&mut self, number: usize) {
        let local = self.float_local(number);
        self.store_field(Access::V128Store, ps(number), |t| t.asm.get(local));
    }

    fn write_back(&mut self) {
        self.store_changed();
        for held in self.words.iter_mut().chain(&mut self.floats) {
            held.dirty = false;
        }
        self.fields = [None; 8];
        self.status = None;
    }

    // The interpreter.

    /// Tells the console where the program is, before a call out of the block.
    pub(super) fn tell(&mut self, pc: u32) {
        let cycles = self.cycles();
        self.store_field(Access::I32Store, offset_of!(Cpu, pc), |t| t.asm.i32(pc));
        self.store_field(Access::I32Store, offset_of!(Cpu, slice), |t| {
            t.asm.get(SLICE);
            t.asm.with(cycles, op::I32_SUB);
        });
    }

    /// After a call: the time may be over early.
    pub(super) fn look_at_slice(&mut self) {
        self.load_field(Access::I32Load, offset_of!(Cpu, slice));
        self.asm.with(self.cycles(), op::I32_ADD);
        self.asm.set(SLICE);
    }

    fn call_execute(&mut self, code: u32) {
        self.tell(self.pc);
        self.asm.get(CPU);
        self.asm.i32(code);
        self.asm.i64(0);
        self.asm.call(self.places.calls.execute);
        self.asm.op(op::DROP);
        self.look_at_slice();
    }

    /// Lets the interpreter run an instruction that always goes on after itself.
    pub(super) fn interpret(&mut self, code: u32) {
        self.write_back();
        self.call_execute(code);
        for held in self.words.iter_mut().chain(&mut self.floats) {
            held.held = false;
        }
        self.singles = 0;
        self.formats_checked = 0;
    }

    /// Lets the interpreter run an instruction that may go elsewhere.
    pub(super) fn interpret_branch(&mut self, code: u32, ends: bool) {
        self.interpret(code);
        let goal = Goal::Field(offset_of!(Cpu, pc));
        if ends {
            return self.exit(goal, self.cycles());
        }
        self.load_field(Access::I32Load, offset_of!(Cpu, pc));
        self.asm.with(self.pc.wrapping_add(4), op::I32_NE);
        self.asm.if_(Hint::Seldom, None);
        self.exit(goal, self.cycles());
        self.asm.end();
    }

    /// Inside an `if`: the interpreter runs the instruction instead of what translated
    /// code would do. It reads the registers `gives` and writes `takes`, floating-point
    /// ones from 64 on; all of them are in variables, or get there on the usual way.
    pub(super) fn lend(&mut self, code: u32, gives: &[usize], takes: &[usize]) {
        for &number in gives {
            if number >= 64 {
                if self.floats[number - 64].dirty {
                    self.store_float(number - 64);
                }
            } else if self.words[number].dirty {
                self.store_word(number);
            }
        }
        self.call_execute(code);
        for &number in takes {
            if number >= 64 {
                self.load_float(number - 64);
            } else {
                self.load_word(number);
            }
        }
    }

    // Ways out.

    /// Loads what a loop keeps in variables, and opens it.
    fn begin_rounds(&mut self, used: Used) {
        for number in (0..WORDS).filter(|number| used.words >> number & 1 != 0) {
            self.hold(number);
            self.words[number].dirty = used.changed_words >> number & 1 != 0;
        }
        for number in (0..32).filter(|number| used.floats >> number & 1 != 0) {
            self.hold_float(number);
            self.floats[number].dirty = used.changed_floats >> number & 1 != 0;
        }
        self.asm.loop_();
        self.kept = Some((used, self.asm.depth));
    }

    /// The next round: everything is again as `begin_rounds` left it.
    fn repeat(&mut self, used: Used, depth: u32) {
        for number in 0..WORDS {
            let Held { held, dirty, .. } = self.words[number];
            if used.words >> number & 1 == 0 {
                if dirty {
                    self.store_word(number);
                }
            } else if !held {
                self.load_word(number);
            }
        }
        for number in 0..32 {
            let Held { held, dirty, .. } = self.floats[number];
            if used.floats >> number & 1 == 0 {
                if dirty {
                    self.store_float(number);
                }
            } else if !held {
                self.load_float(number);
            }
        }
        self.store_conditions();
        self.asm.br(depth);
    }

    /// Leaves the block, which may be inside an `if`.
    pub(super) fn exit(&mut self, goal: Goal, cycles: u32) {
        let itself = matches!(goal, Goal::Known(goal) if goal == self.start);
        let waits = itself && self.console.waits(self.start, self.pc);
        self.asm.get(SLICE);
        self.asm.with(cycles, op::I32_SUB);
        self.asm.tee(SLICE);
        if itself && !waits {
            self.repeats = true;
            if let Some((used, depth)) = self.kept {
                self.asm.with(0, op::I32_GT_S);
                self.asm.if_(Hint::Often, None);
                self.repeat(used, depth);
                self.asm.end();
                self.asm.get(SLICE);
            }
        }
        self.asm.op(op::DROP);
        self.store_changed();
        match goal {
            Goal::Known(goal) => self.asm.i32(goal),
            Goal::Field(place) => self.load_field(Access::I32Load, place),
            Goal::Word(number) => {
                if self.words[number].held {
                    let local = self.word_local(number);
                    self.asm.get(local);
                } else {
                    self.load_field(Access::I32Load, word(number));
                }
                self.asm.with(!3, op::I32_AND);
            }
        }
        self.asm.set(PC);
        self.asm.get(SLICE);
        self.asm.with(0, op::I32_GT_S);
        self.asm.if_(Hint::Often, None);
        if waits {
            leave(&mut self.asm, WAITS);
        } else {
            self.go_on(goal);
        }
        self.asm.end();
        leave(&mut self.asm, 0);
    }

    /// Goes to the block at `PC`. What does not exist has the number 0, which leaves.
    fn go_on(&mut self, goal: Goal) {
        for local in [CPU, SLICE, PC] {
            self.asm.get(local);
        }
        let table = self.places.table;
        match goal {
            Goal::Known(goal) => {
                if let Some(function) = (self.inside)(goal) {
                    return self.asm.go(function);
                }
                self.asm.i32(0);
                let place = table + entry(goal, entries(self.console.hw.model)) as u32 * 4;
                self.asm.access(Access::I32Load, place, true);
            }
            _ => {
                // An entry has four bytes, as an instruction of the console.
                self.asm.get(PC);
                match self.console.hw.model {
                    Model::GameCube => {
                        let within = (entries(Model::GameCube) as u32 - 1) << 2;
                        self.asm.with(within, op::I32_AND);
                    }
                    Model::Wii => {
                        self.asm.with(WITHIN, op::I32_AND);
                        self.asm.get(PC);
                        self.asm.with(MORE_BIT, op::I32_AND);
                        self.asm.with(2, op::I32_SHR_U);
                        self.asm.op(op::I32_OR);
                    }
                }
                self.asm.access(Access::I32Load, table, true);
            }
        }
        self.asm.go_indirect();
    }

    /// Ends the block and gives the console a look at things, with or without time left.
    pub(super) fn end_here(&mut self) {
        self.store_changed();
        self.asm.get(SLICE);
        self.asm.with(self.cycles(), op::I32_SUB);
        self.asm.set(SLICE);
        self.asm.i32(self.pc.wrapping_add(4));
        self.asm.set(PC);
        leave(&mut self.asm, 0);
    }
}

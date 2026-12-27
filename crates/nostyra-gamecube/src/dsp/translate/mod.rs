//! The sound processor's programs, translated for browsers with the tools of the main
//! processor's translator. What is rare is left to the interpreter, one instruction at a
//! time, and so is the end of each stretch of time: both ways stop at the same place.

mod block;
mod calculate;
mod moves;
#[cfg(test)]
mod tests;

use super::bus::Bus;
use super::core::{Core, PROGRAM_WORDS};
use crate::jit::wasm::asm::{self, Asm};
use crate::jit::wasm::bridge::{self, Code};
use block::Block;

/// Why translated code came back, if not because it cannot go on: not enough time for the
/// next block, a jump back that may be waiting, an instruction for the interpreter.
const SHORT: u32 = 1;
const TURN: u32 = 2;
const LENT: u32 = 3;

/// How often the interpreter runs a block before it is translated, and how often those
/// that are translated with it.
const PATIENCE: u8 = 40;
const WARM: u8 = 4;
/// Functions that the table may have before everything starts anew.
const ROOM: u32 = 1 << 14;
/// The longest block, in instructions.
const LONGEST: u32 = 64;

/// Where things are in the core's memory.
struct Places {
    data: u32,
    program: u32,
    filters: u32,
    /// Numbers of the blocks' functions, by address.
    table: u32,
    read: u32,
    write: u32,
}

pub struct Translator {
    code: Code,
    table: Box<[u32; PROGRAM_WORDS]>,
    heat: Box<[u8; PROGRAM_WORDS]>,
    /// Where loops may end. Only there does translated code look for it.
    ends: Box<[bool; PROGRAM_WORDS]>,
    /// The next function's number.
    free: u32,
    /// See `PATIENCE`.
    pub patience: u8,
}

impl Translator {
    pub fn new() -> Option<Self> {
        let mut nothing = Asm::default();
        block::leave(&mut nothing, 0);
        Some(Self {
            code: Code::new(&asm::stubs(nothing))?,
            table: Box::new([0; PROGRAM_WORDS]),
            heat: Box::new([0; PROGRAM_WORDS]),
            ends: Box::new([false; PROGRAM_WORDS]),
            free: 1,
            patience: PATIENCE,
        })
    }

    /// Does what `Core::run` does.
    pub fn run(&mut self, core: &mut Core, bus: &mut Bus, cycles: i64) -> i64 {
        let mut left = cycles.min(i64::from(i32::MAX)) as i32;
        core.begin();
        while left > 0 && !core.halted {
            let passed = if std::mem::take(&mut core.new_program) {
                self.start_anew(core);
                Some(0)
            } else if core.pending != 0 || core.waiting || usize::from(core.pc) >= PROGRAM_WORDS {
                core.next(bus)
            } else {
                Some(self.go_on(core, bus, left))
            };
            let Some(passed) = passed else {
                break;
            };
            left -= passed as i32;
        }
        i64::from(-left).max(0)
    }

    /// Gives the cycles that passed.
    fn go_on(&mut self, core: &mut Core, bus: &mut Bus, left: i32) -> i64 {
        let pc = usize::from(core.pc);
        if self.table[pc] == 0 {
            self.heat[pc] = self.heat[pc].saturating_add(1);
            if self.heat[pc] <= self.patience || !self.translate(core, bus) {
                return Self::interpret(core, bus, left, |pc| self.table[pc] != 0);
            }
        }
        if core.loop_ends.words().any(|end| !self.knows_end(end)) {
            // Everything has to look for this end from now on.
            for end in core.loop_ends.words() {
                if let Some(known) = self.ends.get_mut(usize::from(end)) {
                    *known = true;
                }
            }
            self.clear();
            return 0;
        }
        let (why, after) = self.code.enter_sound(self.table[pc], left, core, bus);
        let passed = i64::from(left) - i64::from(after);
        match why {
            SHORT if after > 0 => passed + Self::interpret(core, bus, after, |_| false),
            TURN => {
                core.look_for_waiting();
                passed
            }
            LENT if after > 0 => passed + core.next(bus).unwrap_or(0),
            _ => passed,
        }
    }

    fn knows_end(&self, at: u16) -> bool {
        self.ends.get(usize::from(at)).copied().unwrap_or(true)
    }

    /// Lets the interpreter run to the end of a block, or of the time.
    fn interpret(
        core: &mut Core,
        bus: &mut Bus,
        left: i32,
        translated: impl Fn(usize) -> bool,
    ) -> i64 {
        let mut passed = 0;
        for _ in 0..LONGEST {
            let Some(cycles) = core.next(bus) else {
                break;
            };
            passed += cycles;
            let pc = usize::from(core.pc);
            let over = passed >= i64::from(left) || core.halted || core.new_program;
            if over || !core.fell_through || pc >= PROGRAM_WORDS || translated(pc) {
                break;
            }
        }
        passed
    }

    fn clear(&mut self) {
        self.code.forget(1, self.free);
        self.table.fill(0);
        self.free = 1;
    }

    fn start_anew(&mut self, core: &Core) {
        self.clear();
        self.heat.fill(0);
        self.ends.fill(false);
        for pair in core.program.windows(2) {
            // `bloop` and `bloopi`. Constants that look like them do no harm.
            if pair[0] & 0xFFE0 == 0x0060 || pair[0] & 0xFF00 == 0x1100 {
                if let Some(end) = self.ends.get_mut(usize::from(pair[1])) {
                    *end = true;
                }
            }
        }
    }

    /// Translates the block at the program counter, and others that run often.
    fn translate(&mut self, core: &Core, bus: &Bus) -> bool {
        if self.free as usize + PROGRAM_WORDS > ROOM as usize {
            self.clear();
        }
        let mut blocks = vec![core.pc];
        let warm = self.heat.iter().zip(self.table.iter()).enumerate();
        blocks.extend(
            warm.filter(|&(pc, (heat, function))| {
                *heat >= WARM && *function == 0 && pc != usize::from(core.pc)
            })
            .map(|(pc, _)| pc as u16),
        );
        let (read, write) = bridge::sound_calls();
        let places = Places {
            data: core.data.as_ptr() as u32,
            program: core.program.as_ptr() as u32,
            filters: bus.devices.filters.as_ptr() as u32,
            table: self.table.as_ptr() as u32,
            read,
            write,
        };
        let inside = |pc: u16| blocks.iter().position(|at| *at == pc).map(|i| i as u32);
        let functions: Vec<Asm> = blocks
            .iter()
            .map(|&pc| Block::translated(&places, &core.program, &self.ends, &inside, pc))
            .collect();
        let base = self.free;
        self.free += functions.len() as u32;
        if !self
            .code
            .add(&asm::module(&functions, base, false), self.free)
        {
            return false;
        }
        for (&pc, function) in blocks.iter().zip(base..) {
            self.table[usize::from(pc)] = function;
        }
        true
    }
}

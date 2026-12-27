//! For the interpreter where a program may not make code, as on iOS: blocks that ran before
//! are kept as a list of functions, one made for each frequent kind of instruction, so that
//! nobody has to find out again what an instruction is. Blocks are forgotten in the same
//! moments as translated ones, and end in the same places.

use crate::blocks::{ends_block, HANDLERS, LONGEST};
use crate::console::{Console, CYCLES_PER_INSTRUCTION};
use crate::model::place_of;

type Run = fn(&mut Console, u32);

#[derive(Clone, Copy)]
struct Step {
    run: Run,
    code: u32,
}

/// A block that begins at `pc`.
#[derive(Clone, Copy, Default)]
struct Block {
    pc: u32,
    first: u32,
    /// 0 for none.
    length: u32,
    /// It is a loop that only waits, see `Console::waits`.
    waits: bool,
}

/// Places for blocks, a power of two: two whose addresses lie this many instructions apart
/// share one.
const BLOCKS: usize = 1 << 18;
/// With so many steps everything is forgotten: they take 16 MB.
const STEPS: usize = 1 << 20;

#[derive(Default)]
pub struct Decoded {
    /// By the lower bits of their address.
    blocks: Vec<Block>,
    steps: Vec<Step>,
    /// Lines of memory that blocks were read from.
    lines: Vec<bool>,
}

fn line(at: u32) -> usize {
    place_of(at & 0x3FFF_FFFF) / 32
}

impl Decoded {
    pub fn clear(&mut self) {
        self.blocks.fill(Block::default());
        self.lines.fill(false);
        self.steps.clear();
    }

    fn forget(&mut self, changed: &mut Vec<u32>) {
        let is_known = |at| self.lines.get(line(at)).copied().unwrap_or(false);
        if changed.drain(..).any(is_known) {
            self.clear();
        }
    }

    /// The block at the program's place. `None` outside of memory.
    fn block(&mut self, console: &Console) -> Option<Block> {
        let pc = console.cpu.pc;
        let place = (pc >> 2) as usize % BLOCKS;
        match self.blocks.get(place) {
            Some(block) if block.pc == pc && block.length != 0 => Some(*block),
            _ => self.read(console, pc, place),
        }
    }

    #[cold]
    fn read(&mut self, console: &Console, pc: u32, place: usize) -> Option<Block> {
        if self.blocks.is_empty() {
            self.blocks = vec![Block::default(); BLOCKS];
            self.lines = vec![false; console.ram.len() / 32];
        }
        if self.steps.len() + LONGEST as usize > STEPS {
            self.clear();
        }
        let first = self.steps.len();
        let mut at = pc;
        for _ in 0..LONGEST {
            let Some(code) = console.code_at(at) else {
                break;
            };
            self.steps.push(Step {
                run: function(code),
                code,
            });
            if let Some(line) = self.lines.get_mut(line(at)) {
                *line = true;
            }
            if ends_block(code) {
                break;
            }
            at = at.wrapping_add(4);
        }
        let length = (self.steps.len() - first) as u32;
        let last = pc.wrapping_add(length.wrapping_sub(1).wrapping_mul(4));
        let block = Block {
            pc,
            first: first as u32,
            length,
            waits: console.waits(pc, last),
        };
        self.blocks[place] = block;
        (length != 0).then_some(block)
    }
}

impl Console {
    /// Runs the slice one instruction at a time, looking at the time where translated code
    /// does: between blocks.
    pub(crate) fn interpret(&mut self) {
        let mut decoded = std::mem::take(&mut self.decoded);
        while self.cpu.slice > 0 {
            if !self.changed_code.is_empty() {
                decoded.forget(&mut self.changed_code);
            }
            let start = self.cpu.pc;
            // Games may replace the handlers of exceptions without telling the caches.
            if start & 0x3FFF_FFFF < HANDLERS {
                if !self.interpret_block() {
                    break;
                }
                continue;
            }
            let Some(block) = decoded.block(self) else {
                self.note(|| format!("the program left memory: {start:08X}"));
                self.idle();
                break;
            };
            let steps = &decoded.steps[block.first as usize..][..block.length as usize];
            let mut next = start;
            let mut done = 0;
            for step in steps {
                next = next.wrapping_add(4);
                done += 1;
                self.cpu.slice -= CYCLES_PER_INSTRUCTION;
                (step.run)(self, step.code);
                if self.cpu.pc != next {
                    break;
                }
            }
            self.counts.instructions += u64::from(done);
            if self.cpu.pc == start && self.cpu.slice > 0 {
                let waits = if done == block.length {
                    block.waits
                } else {
                    self.waits(start, next.wrapping_sub(4))
                };
                if waits && self.waits_for_memory(start) {
                    self.idle();
                }
            }
        }
        self.decoded = decoded;
    }
}

/// Runs an instruction whose bits under `MASK` are `BITS`. The compiler knows these, and
/// leaves of the whole interpreter only what such an instruction needs.
fn known<const MASK: u32, const BITS: u32>(console: &mut Console, code: u32) {
    debug_assert_eq!(code & MASK, BITS);
    console.step(code & !MASK | BITS);
}

/// Gives the function for `$code` if it has these bits.
macro_rules! look {
    ($code:ident, $mask:expr, $shift:expr, $group:expr; $($kind:literal)*) => {
        match $code & $mask {
            $(bits if bits == $group << 26 | $kind << $shift => {
                return known::<{ $mask }, { $group << 26 | $kind << $shift }>;
            })*
            _ => {}
        }
    };
}

const GROUP: u32 = 0xFC00_0000;
/// The kind of an instruction in its lower bits, with the one that wants the result compared.
const KIND: u32 = GROUP | 0x7FF;
/// The same where a third register stands in between.
const SHORT_KIND: u32 = GROUP | 0x3F;
/// A branch's condition, and whether it is relative and comes back.
const BRANCH: u32 = GROUP | 31 << 21 | 3;

fn function(code: u32) -> Run {
    // Loading a number is adding to nothing.
    look!(code, GROUP | 31 << 16, 26, 0; 14 15);
    // If true, if false, counting down.
    look!(code, BRANCH, 21, 16; 12 4 16);
    // Returns, and jumps to addresses in registers.
    look!(code, KIND | 31 << 21, 0, 19; 0x0280_0020 0x0280_0420 0x0280_0421 0x0180_0020 0x0080_0020);
    look!(code, GROUP | 3, 0, 18; 0 1);
    look!(code, GROUP | 1, 0, 20; 0);
    look!(code, GROUP | 1, 0, 21; 0 1);
    look!(code, GROUP, 26, 0;
        7 8 10 11 12 13 14 15 24 25 26 27 28 29
        32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 60 61);
    look!(code, KIND, 1, 31;
        0 32 8 10 40 104 136 138 200 202 234 266 235 459 491 11 75 19 24 536 792 824
        26 28 60 124 316 444 922 954 339 467 1014 86 983
        23 55 87 119 151 183 215 247 279 311 343 375 407 439 535 567 599 631 663 695 727 759);
    look!(code, KIND, 0, 31; 57 81 209 533 889 1073 1845 1909);
    look!(code, SHORT_KIND, 1, 59; 18 20 21 25 28 29 30 31);
    look!(code, SHORT_KIND, 1, 63; 18 20 21 23 25 28 29 30 31);
    look!(code, KIND, 1, 63; 0 32 12 15 40 72 136 264);
    look!(code, SHORT_KIND, 1, 4; 10 11 12 13 14 15 18 20 21 23 24 25 28 29 30 31);
    look!(code, KIND, 1, 4; 0 32 40 72 136 264 528 560 592 624 1014);
    Console::execute
}

#[cfg(test)]
mod tests {
    use super::*;

    const LI_R3_1: u32 = 0x3860_0001;
    const LI_R3_2: u32 = 0x3860_0002;
    const HERE: u32 = 0x4800_0000;

    /// What is in register 3 after the code at `at` ran, was changed, and ran again.
    fn after_change(at: u32, tells: bool) -> u32 {
        let mut console = Console::new();
        // Looking for waiting loops reads code from memory.
        console.rounds.off = true;
        for code in [LI_R3_1, LI_R3_2] {
            console.write32(at, code);
            console.write32(at + 4, HERE);
            if tells {
                console.forget_code(at, 32);
            }
            console.cpu.pc = at;
            console.run_slice();
        }
        console.cpu.gpr[3]
    }

    #[test]
    fn changed_code_is_read_again_when_the_program_says_so() {
        assert_eq!(after_change(0x8000, true), 2);
        // The cache still has the old one, as in translated code.
        assert_eq!(after_change(0x8000, false), 1);
        assert_eq!(after_change(0x0C00, false), 2);
    }

    #[test]
    fn a_full_memory_of_blocks_begins_anew() {
        let mut console = Console::new();
        console.rounds.off = true;
        console.write32(0x8000, LI_R3_1);
        console.write32(0x8004, HERE);
        console.decoded.steps = vec![
            Step {
                run: Console::execute,
                code: 0
            };
            STEPS
        ];
        console.cpu.pc = 0x8000;
        console.run_slice();
        assert_eq!(console.cpu.gpr[3], 1);
        assert!(console.decoded.steps.len() < 10);
    }
}

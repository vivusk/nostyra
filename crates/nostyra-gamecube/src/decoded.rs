//! For the interpreter where a program may not make code, as on iOS: blocks that ran before
//! are kept as a list of functions, one made for each frequent kind of instruction, so that
//! nobody has to find out again what an instruction is. Blocks are forgotten in the same
//! moments as translated ones, and end in the same places.

use crate::blocks::{ends_block, HANDLERS, LONGEST};
use crate::console::{Console, CYCLES_PER_INSTRUCTION};
use crate::cpu::{msr, vector};
use crate::interp::needs_fpu;
use crate::model::place_of;

mod access;
mod choose;
mod flow;
mod steps;
mod windows;
mod works;

pub use steps::Lag;
use steps::Step;
pub use windows::Windows;

/// A block that begins at `pc`.
#[derive(Clone, Copy, Default)]
struct Block {
    pc: u32,
    first: u32,
    length: u16,
    /// The first instruction that needs the floating-point unit, or the length.
    fpu_from: u16,
    /// Whether its first so many instructions are a loop that only waits, if the last of
    /// them jumps to the first. See `Console::waits`.
    looked_at: u16,
    waits: bool,
}

/// Places for blocks, a power of two: of two whose addresses lie this many instructions
/// apart only the later one is found.
const PLACES: usize = 1 << 18;
/// With so many steps everything is forgotten: they take 16 MB.
const STEPS: usize = 1 << 20;

#[derive(Default)]
pub struct Decoded {
    /// By the lower bits of their address, one more than their number.
    places: Vec<u32>,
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
        self.places.fill(0);
        self.lines.fill(false);
        self.blocks.clear();
        self.steps.clear();
    }

    fn forget(&mut self, changed: &mut Vec<u32>) {
        let is_known = |at| self.lines.get(line(at)).copied().unwrap_or(false);
        if changed.drain(..).any(is_known) {
            self.clear();
        }
    }

    /// The number of the block at an address.
    #[inline(always)]
    fn find(&self, pc: u32) -> Option<usize> {
        let place = (pc >> 2) as usize % PLACES;
        let number = (*self.places.get(place)? as usize).wrapping_sub(1);
        self.blocks
            .get(number)
            .is_some_and(|block| block.pc == pc)
            .then_some(number)
    }

    /// Makes the block at the program's place. `None` outside of memory.
    #[cold]
    fn read(&mut self, console: &Console) -> Option<usize> {
        let pc = console.cpu.pc;
        if self.places.is_empty() {
            self.places = vec![0; PLACES];
            self.lines = vec![false; console.ram.len() / 32];
        }
        if self.steps.len() + LONGEST as usize > STEPS {
            self.clear();
        }
        let first = self.steps.len();
        let (mut length, mut fpu_from, mut before) = (0, None, None);
        while u32::from(length) < LONGEST {
            let at = pc.wrapping_add(u32::from(length) * 4);
            let Some(code) = console.code_at(at) else {
                break;
            };
            if needs_fpu(code) {
                fpu_from = fpu_from.or(Some(length));
            }
            length += 1;
            if let (Some(before), Some(step)) = (before, self.steps[first..].last_mut()) {
                step.join(before, code);
            }
            self.steps.push(Step::new(code, at, length));
            before = Some(code);
            if let Some(line) = self.lines.get_mut(line(at)) {
                *line = true;
            }
            if ends_block(code) {
                break;
            }
        }
        if length == 0 {
            return None;
        }
        self.blocks.push(Block {
            pc,
            first: first as u32,
            length,
            fpu_from: fpu_from.unwrap_or(length),
            looked_at: 0,
            waits: false,
        });
        self.places[(pc >> 2) as usize % PLACES] = self.blocks.len() as u32;
        Some(self.blocks.len() - 1)
    }

    /// Whether the first `length` instructions of a block are a loop that only waits.
    fn waits(&mut self, console: &Console, number: usize, length: u16) -> bool {
        let block = &mut self.blocks[number];
        if block.looked_at != length {
            block.looked_at = length;
            let last = block.pc.wrapping_add((u32::from(length) - 1) * 4);
            block.waits = console.waits(block.pc, last);
        }
        block.waits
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
            let Some(number) = decoded.find(start) else {
                // Games may replace the handlers of exceptions without telling the caches.
                if start & 0x3FFF_FFFF < HANDLERS {
                    if !self.interpret_block() {
                        break;
                    }
                } else if decoded.read(self).is_none() {
                    self.note(|| format!("the program left memory: {start:08X}"));
                    self.idle();
                    break;
                }
                continue;
            };
            let block = decoded.blocks[number];
            let steps = &decoded.steps[block.first as usize..][..usize::from(block.length)];
            let done = self.run_block(&block, steps);
            self.counts.instructions += u64::from(done);
            if self.cpu.pc == start
                && self.cpu.slice > 0
                && decoded.waits(self, number, done)
                && self.waits_for_memory(start)
            {
                self.idle();
            }
        }
        self.decoded = decoded;
    }

    /// Gives how many instructions it ran.
    #[inline(always)]
    fn run_block(&mut self, block: &Block, steps: &[Step]) -> u16 {
        self.lag = Lag {
            start: block.pc,
            ..Lag::default()
        };
        let usual = self.cpu.msr & windows::LOOKED_AT == self.windows.fits;
        let done = if usual || self.make_ready(block) {
            block.length - (steps[0].run)(self, steps) as u16
        } else {
            self.run_without_fpu(block, steps)
        };
        self.cpu.slice -= i32::from(done - self.lag.counted) * CYCLES_PER_INSTRUCTION;
        self.lag = Lag::default();
        done
    }

    /// False if the block needs the floating-point unit, and it is off.
    #[cold]
    fn make_ready(&mut self, block: &Block) -> bool {
        self.windows.prepare(self.cpu.msr);
        self.cpu.msr & msr::FP != 0 || block.fpu_from == block.length
    }

    /// The first instruction that needs the unit goes to an exception's handler.
    #[cold]
    fn run_without_fpu(&mut self, block: &Block, steps: &[Step]) -> u16 {
        let before = &steps[..usize::from(block.fpu_from)];
        let at = block.pc.wrapping_add(u32::from(block.fpu_from) * 4);
        if let [first, ..] = before {
            let left = (first.run)(self, before) as u16;
            if left != 0 || self.cpu.pc != at {
                return block.fpu_from - left;
            }
        }
        self.cpu.interrupt(vector::FP_UNAVAILABLE, at, 0);
        block.fpu_from + 1
    }
}

#[cfg(test)]
mod tests;

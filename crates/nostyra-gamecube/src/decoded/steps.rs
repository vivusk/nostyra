//! What a kept block consists of: a step for each instruction, with a function that does it.
//! Where a frequent pair of instructions begins, the function does both.

use super::choose::{pair_of, run_of};
use super::flow::Run;
use crate::console::Console;

#[derive(Clone, Copy)]
pub struct Step {
    pub run: Run,
    /// The instruction, or for a branch where it leads.
    pub code: u32,
    /// Instructions from the block's start to the one behind this.
    pub ahead: u16,
    /// For a branch with a condition: the condition field, and the bit in it.
    pub field: u8,
    pub bit: u8,
}

/// How far the program is in a block. The place and the time are not kept with every
/// instruction, as few of them ask: `catch_up` works them out then.
#[derive(Clone, Copy, Default)]
pub struct Lag {
    /// Where the block begins.
    pub start: u32,
    /// Instructions begun.
    pub ahead: u16,
    /// Those of them that the time and the place already count.
    pub counted: u16,
}

impl Console {
    /// Before anything that asks for the time or the place, or changes them.
    #[inline(always)]
    pub fn catch_up(&mut self) {
        let Lag {
            start,
            ahead,
            counted,
        } = self.lag;
        if ahead != counted {
            self.cpu.slice -= i32::from(ahead) - i32::from(counted);
            self.lag.counted = ahead;
            self.cpu.pc = start.wrapping_add(u32::from(ahead) * 4);
        }
    }
}

impl Step {
    /// The instruction `code` at `pc`, after which the block has `ahead` instructions.
    pub fn new(code: u32, pc: u32, ahead: u16) -> Self {
        let bit = code >> 16 & 31;
        let (run, leads_to) = run_of(code);
        Self {
            run,
            code: leads_to.map_or(code, |offset| pc.wrapping_add(offset)),
            ahead,
            field: (bit >> 2) as u8,
            bit: 8 >> (bit & 3),
        }
    }

    /// `code` stands here, `next` behind it: if there is a function for both, it is taken.
    /// The step behind stays as it is, for those who come there on their own.
    pub fn join(&mut self, code: u32, next: u32) {
        if let Some(run) = pair_of(code, next) {
            self.run = run;
        }
    }
}

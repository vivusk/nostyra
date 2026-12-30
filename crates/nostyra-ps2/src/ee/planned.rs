//! Runs blocks by plans that are made once and kept: which functions a block consists of,
//! and when the time has to be right. `interpret_block` finds all that out again for every
//! instruction; what comes out is the same. For machines on which nothing may be
//! translated.

use std::collections::HashMap;

use super::op::{branches, cycles, ends_block, stands_alone, LONGEST};
use super::steps::{self, Run};
use crate::bus::RAM_BYTES;
use crate::console::Console;
use crate::suspects::{Suspects, PAGE};

/// With more blocks than that all are forgotten.
const MOST_BLOCKS: usize = 1 << 16;

#[derive(Clone, Copy)]
struct Step {
    run: Run,
    code: u32,
    /// Cycles since the time was last right, with this instruction's; 0 if it does not
    /// matter to it.
    owed: u16,
    /// Instructions from the block's start to the one behind this.
    ahead: u16,
}

/// A branch with its delay slot.
struct Branch {
    code: u32,
    pc: u32,
    slot: Run,
    slot_code: u32,
    slot_cycles: i32,
}

struct Block {
    start: u32,
    steps: Box<[Step]>,
    /// Cycles after the last step for which the time was right.
    owed: i32,
    branch: Option<Branch>,
    /// Behind the block, if there are cycles owed and it has no branch.
    after: u32,
    source: Box<[u32]>,
}

struct Blocks {
    /// By address, one more than the place in `all`. Only what is used takes memory.
    table: Vec<u32>,
    all: Vec<Block>,
    /// The blocks that have code in a page.
    pages: HashMap<u32, Vec<u32>>,
}

#[derive(Default)]
pub struct Plans {
    pub suspects: Suspects,
    /// Away while it runs.
    blocks: Option<Box<Blocks>>,
}

impl Block {
    fn new(console: &Console, start: u32) -> Self {
        let mut source = Vec::new();
        let mut steps = Vec::new();
        let (mut owed, mut pc, mut branch) = (0, start, None);
        for count in 0..LONGEST {
            let code = console.code_at(pc);
            if branches(code) {
                let slot = console.code_at(pc.wrapping_add(4));
                source.extend([code, slot]);
                if count == 0 || !stands_alone(code, slot) {
                    owed += 1;
                    branch = Some(Branch {
                        code,
                        pc,
                        slot: steps::of(slot),
                        slot_code: slot,
                        slot_cycles: cycles(slot) as i32,
                    });
                }
                break;
            }
            source.push(code);
            pc = pc.wrapping_add(4);
            owed += cycles(code) as i32;
            let matters = !steps::calculates(code);
            // Most delay slots and gaps are `nop`.
            if code != 0 {
                steps.push(Step {
                    run: steps::of(code),
                    code,
                    owed: if matters { owed as u16 } else { 0 },
                    ahead: count as u16 + 1,
                });
            }
            if matters {
                owed = 0;
            }
            if ends_block(code) {
                break;
            }
        }
        Self {
            start,
            steps: steps.into(),
            owed,
            branch,
            after: pc,
            source: source.into(),
        }
    }

    #[inline(always)]
    fn run(&self, console: &mut Console) {
        for step in &self.steps {
            if step.owed != 0 {
                console.cpu.slice -= i32::from(step.owed);
                console.cpu.pc = self.start.wrapping_add(u32::from(step.ahead) * 4);
            }
            (step.run)(console, step.code);
        }
        console.cpu.slice -= self.owed;
        if let Some(branch) = &self.branch {
            let (goal, likely) = console.goal(branch.code, branch.pc);
            let after = branch.pc.wrapping_add(8);
            console.cpu.pc = goal.unwrap_or(after);
            if goal.is_some() || !likely {
                console.cpu.slice -= branch.slot_cycles;
                (branch.slot)(console, branch.slot_code);
            }
        } else if self.owed != 0 {
            console.cpu.pc = self.after;
        }
    }

    fn pages(&self) -> std::ops::RangeInclusive<u32> {
        let last = self.start + self.source.len() as u32 * 4 - 1;
        self.start / PAGE..=last / PAGE
    }
}

impl Blocks {
    fn new() -> Self {
        Self {
            table: vec![0; RAM_BYTES / 4],
            all: Vec::new(),
            pages: HashMap::new(),
        }
    }

    fn find(&mut self, console: &mut Console, pc: u32) -> usize {
        let known = self.table[pc as usize / 4];
        if known != 0 {
            return known as usize - 1;
        }
        if self.all.len() >= MOST_BLOCKS {
            for block in self.all.drain(..) {
                self.table[block.start as usize / 4] = 0;
            }
            self.pages.clear();
        }
        let block = Block::new(console, pc);
        for page in block.pages() {
            console.plans.suspects.watch(page);
            self.pages.entry(page).or_default().push(pc);
        }
        self.all.push(block);
        self.table[pc as usize / 4] = self.all.len() as u32;
        self.all.len() - 1
    }

    /// Leaves out the blocks in these pages whose code is another one now.
    fn look_again(&mut self, console: &Console, pages: Vec<u32>) {
        for page in pages {
            let Some(starts) = self.pages.get_mut(&page) else {
                continue;
            };
            starts.retain(|&pc| {
                let entry = &mut self.table[pc as usize / 4];
                let Some(block) = (*entry as usize).checked_sub(1).map(|at| &self.all[at]) else {
                    return false;
                };
                let places = (pc..).step_by(4);
                let same = |(code, at): (&u32, u32)| *code == console.code_at(at);
                let is_right = block.source.iter().zip(places).all(same);
                if !is_right {
                    *entry = 0;
                }
                is_right
            });
        }
    }
}

impl Console {
    /// Runs until the slice is over.
    pub fn run_plans(&mut self) {
        let blocks = self.plans.blocks.take();
        let mut blocks = blocks.unwrap_or_else(|| Box::new(Blocks::new()));
        let mut turns = 0u32;
        while self.cpu.slice > 0 {
            if !self.plans.suspects.is_empty() {
                let suspects = self.plans.suspects.take();
                blocks.look_again(self, suspects);
            }
            let start = self.cpu.pc;
            if start as usize >= RAM_BYTES || start & 3 != 0 {
                self.interpret_block();
            } else {
                let at = blocks.find(self, start);
                blocks.all[at].run(self);
            }
            if self.cpu.pc != start {
                turns = 0;
                continue;
            }
            turns += 1;
            if turns.is_multiple_of(16) {
                self.shorten(start);
            }
        }
        self.plans.blocks = Some(blocks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_changes_gets_new_plans() {
        const PROGRAM: u32 = 0x10_0000;
        let mut console = Console::new();
        // daddiu r2, r2, 1; a branch to itself with `nop`
        for (at, code) in [(0, 0x6442_0001), (4, 0x1000_FFFF), (8, 0)] {
            console.write32(PROGRAM + at, code);
        }
        let run = |console: &mut Console| {
            console.cpu.pc = PROGRAM;
            console.cpu.slice = 3;
            console.run_plans();
            console.cpu.r(2)
        };
        assert_eq!([run(&mut console), run(&mut console)], [1, 2]);
        console.write32(PROGRAM, 0x6442_0010);
        console.code_changed();
        assert_eq!([run(&mut console), run(&mut console)], [18, 34]);
    }
}

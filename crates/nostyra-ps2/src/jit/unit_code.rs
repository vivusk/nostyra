//! The translated programs of the vector units in memory, for processors that run code
//! from there.

use super::calls;
use super::machine::{self, UnitStubs, LARGEST_BLOCK};
use super::memory::{CodeMemory, UNIT};
use super::translate::{UnitTranslator, Way};
use super::units::{Exit, Programs, STATE};
use super::Work;
use crate::vu::plan::Plan;
use crate::vu::Vu;

/// Room for translated programs, in units.
const ROOM: usize = (48 << 20) / UNIT;

impl Programs {
    /// The way to the block at `pc` for the state with this number.
    pub fn way(&self, number: usize, pc: u32) -> Way {
        Way::to(self.tables[number][pc as usize] as usize / UNIT)
    }
}

pub struct UnitCode {
    memory: CodeMemory,
    stubs: UnitStubs,
    first_free: usize,
    free: usize,
}

impl UnitCode {
    pub fn new() -> Option<Self> {
        if !machine::ready() {
            return None;
        }
        let mut memory = CodeMemory::new(ROOM)?;
        let (code, stubs) = machine::unit_stubs(&calls::calls());
        memory.write(0, &code);
        Some(Self {
            memory,
            stubs,
            first_free: code.len(),
            free: code.len(),
        })
    }

    /// Whether the code has addresses that are wrong now: here it has none.
    pub fn moved(&mut self, _: usize, _: &Vu) -> bool {
        false
    }

    pub fn is_full(&self) -> bool {
        self.free + LARGEST_BLOCK > self.memory.units()
    }

    pub fn clear(&mut self) {
        self.free = self.first_free;
    }

    /// Where the block is with this entry in the tables.
    pub fn place(&self, entry: u32) -> usize {
        entry as usize / UNIT
    }

    /// Translates the block for the state with number `at.0` at pair `at.1`, and enters
    /// it in the tables.
    pub fn translate(
        &mut self,
        vu: &mut Vu,
        programs: &mut Programs,
        exits: &mut Vec<Exit>,
        at: (usize, u32),
        work: &mut Work,
    ) {
        let (number, pc) = at;
        let plan = Plan::new(vu, pc, &programs.keys[number]);
        let at = self.free;
        let block = UnitTranslator::new(vu, &self.stubs, programs, exits, at).block(&plan);
        self.memory.write(at, &block);
        self.free += block.len();
        programs.tables[number][pc as usize] = (at * UNIT) as u32;
        work.blocks += 1;
        work.instructions += plan.steps.len() as u64;
        work.written += block.len() as u64;
    }

    /// The block behind an exit exists now: the branch at `place` goes there.
    pub fn link(&mut self, place: usize, at: usize) {
        self.memory.write(place, &machine::link(place, at));
    }

    /// Runs the block at `at` and what follows, until it comes back. Tells why.
    pub fn run(
        &self,
        at: usize,
        vu: &mut Vu,
        state: &mut [u32; STATE],
        kick: &mut dyn FnMut(&mut Vu, u32),
    ) -> u64 {
        self.memory.run_unit(self.stubs.enter, at, vu, state, kick)
    }
}

//! The translated programs of the vector units in a page.

use super::machine::bridge::{nothing, Code, Places};
use super::machine::{code, ROOM, UNIT_STUBS};
use super::translate::{UnitTranslator, Way};
use super::units::{Exit, Programs, STATE};
use super::Work;
use crate::vu::plan::Plan;
use crate::vu::Vu;

/// The most blocks in a module.
const LARGEST_MODULE: usize = 128;

impl Programs {
    /// The way to the block at `pc` for the state with this number. If it does not exist,
    /// it is translated together with those that are already on the list.
    pub fn way(&mut self, number: usize, pc: u32) -> Way {
        let at = (number, pc);
        let entry = &self.tables[number][pc as usize];
        let slot = (&raw const *entry) as usize;
        let mut known = None;
        if *entry == 0 {
            known = self.group.iter().position(|other| *other == at);
            if known.is_none() && self.group.len() < LARGEST_MODULE {
                known = Some(self.group.len());
                self.group.push(at);
            }
        }
        Way { known, slot }
    }
}

pub struct UnitCode {
    code: Code,
    /// The next function's number.
    free: u32,
    places: [Option<Places>; 2],
    /// The unit that runs now.
    unit: usize,
}

impl UnitCode {
    /// `None` where the page does not help.
    pub fn new() -> Option<Self> {
        Some(Self {
            code: Code::new(nothing())?,
            free: 1,
            places: [None; 2],
            unit: 0,
        })
    }

    /// Whether the code has addresses that are wrong now.
    pub fn moved(&mut self, unit: usize, vu: &Vu) -> bool {
        self.unit = unit;
        let places = self.code.places(&vu.data, &[]);
        let old = self.places[unit].replace(places);
        old.is_some_and(|old| old != places)
    }

    pub fn is_full(&self) -> bool {
        self.free + LARGEST_MODULE as u32 > ROOM
    }

    pub fn clear(&mut self) {
        self.code.forget(1, self.free);
        self.free = 1;
    }

    /// The number of the block with this entry in the tables: that itself.
    pub fn place(&self, entry: u32) -> usize {
        entry as usize
    }

    /// Translates the block for the state with number `at.0` at pair `at.1` and those that
    /// it leads to, and enters them in the tables.
    pub fn translate(
        &mut self,
        vu: &mut Vu,
        programs: &mut Programs,
        exits: &mut Vec<Exit>,
        at: (usize, u32),
        work: &mut Work,
    ) {
        let Some(places) = self.places[self.unit] else {
            return;
        };
        programs.group = vec![at];
        let mut functions = Vec::new();
        while let Some(&(number, pc)) = programs.group.get(functions.len()) {
            let plan = Plan::new(vu, pc, &programs.keys[number]);
            let block = UnitTranslator::new(vu, &UNIT_STUBS, programs, exits, places);
            functions.push(block.block(&plan));
            work.blocks += 1;
            work.instructions += plan.steps.len() as u64;
        }
        let base = self.free;
        self.free += functions.len() as u32;
        let module = code::module(&functions, base, false);
        work.written += module.len() as u64;
        let there = self.code.add(&module, self.free);
        for (i, (number, pc)) in std::mem::take(&mut programs.group).iter().enumerate() {
            // Without the module this leads to the block that does nothing.
            if there {
                programs.tables[*number][*pc as usize] = base + i as u32;
            }
        }
    }

    /// Exits look for their block each time.
    pub fn link(&mut self, _: usize, _: usize) {}

    /// Runs the block at `at` and what follows, until it comes back. Tells why.
    pub fn run(
        &self,
        at: usize,
        vu: &mut Vu,
        state: &mut [u32; STATE],
        kick: &mut dyn FnMut(&mut Vu, u32),
    ) -> u64 {
        self.code.enter_unit(at as u32, vu, state, kick)
    }
}

//! Translated code for processors that run it from memory.

use std::collections::HashMap;

use super::machine::{self, Stubs, Translator, Unit, LARGEST_BLOCK};
use super::memory::{self, CodeMemory};
use super::{line, Work, STALE, WAITS};
use crate::console::{Console, CYCLES_PER_INSTRUCTION};
use crate::model::Model;

/// Room for translated code, in units: instructions of a machine where all have the same
/// length, or bytes.
const ROOM: usize = (64 << 20) / UNIT;
pub(super) const UNIT: usize = size_of::<Unit>();
/// The table of blocks has an entry for every instruction that memory can hold: 32 MB on a
/// GameCube. On a Wii it is that of 64 MB, and again so many for the second memory.
pub(super) const fn entries(model: Model) -> usize {
    match model {
        Model::GameCube => 8 << 20,
        Model::Wii => 32 << 20,
    }
}

/// The part of an address that finds its entry among those of one memory on a Wii, and the
/// bit that tells which memory.
pub(super) const WITHIN: u32 = 0x03FF_FFFC;
pub(super) const MORE_BIT: u32 = 0x1000_0000;

/// A block of the console's code, translated.
pub(super) struct Block {
    pub code: Vec<Unit>,
    /// Branches to blocks that did not exist yet: the block's address, and the place of
    /// the branch.
    pub links: Vec<(u32, usize)>,
    /// Instructions of the console in it.
    pub length: u32,
}

/// The entry of an address in a table of `entries`.
fn entry(pc: u32, entries: usize) -> usize {
    let more = (pc & MORE_BIT) >> 2;
    (((pc & WITHIN) | more) >> 2) as usize & (entries - 1)
}

pub struct Jit {
    memory: CodeMemory,
    stubs: Stubs,
    /// Bytes from the start of the code memory to each address's block; 0 leads out.
    table: Vec<u32>,
    filled: Vec<u32>,
    /// Lines of 32 bytes that blocks come from.
    lines: Vec<bool>,
    /// Branches that wait for a block.
    waiting: HashMap<u32, Vec<usize>>,
    first_free: usize,
    free: usize,
    pub work: Work,
}

impl Jit {
    /// `None` where a program may not make code, or for a processor that is too old.
    pub fn new() -> Option<Self> {
        Self::of(Model::GameCube)
    }

    pub fn of(model: Model) -> Option<Self> {
        if !machine::ready() {
            return None;
        }
        let mut memory = CodeMemory::new(ROOM)?;
        let (code, stubs) = machine::stubs(&memory::calls(), model);
        memory.write(0, &code);
        let free = code.len();
        Some(Self {
            memory,
            stubs,
            table: vec![0; entries(model)],
            filled: Vec::new(),
            lines: vec![false; model.memory_bytes() / 32],
            waiting: HashMap::new(),
            first_free: free,
            free,
            work: Work::default(),
        })
    }

    /// Runs the console's slice.
    pub(crate) fn run(mut self: Box<Self>, console: &mut Console) -> Box<Self> {
        while console.cpu.slice > 0 {
            self.forget_changed(console);
            let pc = console.cpu.pc;
            let mut at = self.table[entry(pc, self.table.len())] as usize / UNIT;
            if at == 0 {
                match self.translate(console) {
                    Some(new) => at = new,
                    None => {
                        console.note(|| format!("the program left memory: {pc:08X}"));
                        console.idle();
                        break;
                    }
                }
            }
            let before = console.now();
            let why = self
                .memory
                .enter(self.stubs.enter, at, console, &self.table);
            let passed = console.now().wrapping_sub(before);
            console.counts.instructions += passed / CYCLES_PER_INSTRUCTION as u64;
            if why == STALE {
                self.clear();
            }
            if why == WAITS && console.waits_for_memory(console.cpu.pc) {
                console.idle();
            }
        }
        self
    }

    fn translate(&mut self, console: &Console) -> Option<usize> {
        if self.free + LARGEST_BLOCK > self.memory.units() {
            self.clear();
        }
        let at = self.free;
        let table = &self.table;
        let known = |pc: u32| match table[entry(pc, table.len())] {
            0 => None,
            offset => Some(offset as usize / UNIT),
        };
        let block = Translator::new(console, &self.stubs, &known, at).block()?;
        let pc = console.cpu.pc;
        self.memory.write(at, &block.code);
        self.free += block.code.len();
        let entry = entry(pc, self.table.len());
        self.table[entry] = (at * UNIT) as u32;
        self.filled.push(pc);
        for at in (pc & !31..pc + block.length * 4).step_by(32) {
            if let Some(line) = self.lines.get_mut(line(at)) {
                *line = true;
            }
        }
        for (goal, place) in block.links {
            self.waiting.entry(goal).or_default().push(at + place);
        }
        for place in self.waiting.remove(&pc).unwrap_or_default() {
            self.memory.write(place, &machine::link(place, at));
        }
        self.work.blocks += 1;
        self.work.instructions += u64::from(block.length);
        self.work.written += block.code.len() as u64;
        Some(at)
    }

    fn forget_changed(&mut self, console: &mut Console) {
        if console.changed_code.is_empty() {
            return;
        }
        let touched = console
            .changed_code
            .drain(..)
            .any(|at| self.lines.get(line(at)).copied().unwrap_or(false));
        if touched {
            self.clear();
        }
    }

    /// Forgets all translated code.
    pub fn clear(&mut self) {
        for pc in self.filled.drain(..) {
            let entry = entry(pc, self.table.len());
            self.table[entry] = 0;
            // Every line of a block is marked; the longest block has this many.
            let first = line(pc);
            let last = first + crate::blocks::LONGEST as usize / 8 + 1;
            let end = last.min(self.lines.len() - 1);
            self.lines[first.min(end)..=end].fill(false);
        }
        self.waiting.clear();
        self.free = self.first_free;
        self.work.cleared += 1;
    }
}

//! Translates the console's code into this machine's, a block at a time. Everything here
//! can be thrown away at any moment: saved states never contain any of it.

mod asm;
mod floating;
mod integer;
mod memory;
mod regs;
mod stubs;
mod translate;

use std::collections::HashMap;

use crate::bus::RAM_BYTES;
use crate::console::{Console, CYCLES_PER_INSTRUCTION};
use asm::Asm;
use memory::CodeMemory;
use stubs::{Stubs, STALE, WAITS};
use translate::Translator;

/// Room for translated code, in instructions of this machine.
const ROOM: usize = 16 << 20;
/// More than any block needs.
const LARGEST_BLOCK: usize = 16 << 10;
/// Entries of the table: one for every instruction that memory can hold.
const ENTRIES: usize = 8 << 20;

/// What the translator did, for measuring.
#[derive(Default, Clone, Copy, Debug)]
pub struct Work {
    pub blocks: u64,
    pub instructions: u64,
    pub written: u64,
    pub cleared: u64,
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

fn entry(pc: u32) -> usize {
    (pc >> 2) as usize & (ENTRIES - 1)
}

impl Jit {
    /// `None` where a program may not make code.
    pub fn new() -> Option<Self> {
        let mut memory = CodeMemory::new(ROOM)?;
        let mut asm = Asm::default();
        let stubs = stubs::build(&mut asm, &memory::calls());
        memory.write(0, &asm.code);
        let free = asm.code.len();
        Some(Self {
            memory,
            stubs,
            table: vec![0; ENTRIES],
            filled: Vec::new(),
            lines: vec![false; RAM_BYTES / 32],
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
            let mut at = self.table[entry(pc)] as usize / 4;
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
        if self.free + LARGEST_BLOCK > self.memory.words() {
            self.clear();
        }
        let at = self.free;
        let table = &self.table;
        let known = |pc: u32| match table[entry(pc)] {
            0 => None,
            offset => Some(offset as usize / 4),
        };
        let block = Translator::new(console, &self.stubs, &known, at).block()?;
        let pc = console.cpu.pc;
        self.memory.write(at, &block.code);
        self.free += block.code.len();
        self.table[entry(pc)] = at as u32 * 4;
        self.filled.push(pc);
        for line in (pc & !31..pc + block.length * 4).step_by(32) {
            if let Some(line) = self.lines.get_mut((line & 0x3FFF_FFFF) as usize / 32) {
                *line = true;
            }
        }
        for (goal, place) in block.links {
            self.waiting.entry(goal).or_default().push(at + place);
        }
        for place in self.waiting.remove(&pc).unwrap_or_default() {
            let mut branch = Asm::default();
            branch.b_by(at as i64 - place as i64, false);
            self.memory.write(place, &branch.code);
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
        let touched = console.changed_code.drain(..).any(|at| {
            let line = (at & 0x3FFF_FFFF) as usize / 32;
            self.lines.get(line).copied().unwrap_or(false)
        });
        if touched {
            self.clear();
        }
    }

    /// Forgets all translated code.
    pub fn clear(&mut self) {
        for pc in self.filled.drain(..) {
            self.table[entry(pc)] = 0;
            // Every line of a block is marked; the longest block has this many.
            let first = (pc & 0x3FFF_FFFF) as usize / 32;
            let last = first + crate::blocks::LONGEST as usize / 8 + 1;
            let end = last.min(self.lines.len() - 1);
            self.lines[first.min(end)..=end].fill(false);
        }
        self.waiting.clear();
        self.free = self.first_free;
        self.work.cleared += 1;
    }
}

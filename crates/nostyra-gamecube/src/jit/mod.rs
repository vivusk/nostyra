//! Translates the console's code into this machine's, a block at a time. Everything here
//! can be thrown away at any moment: saved states never contain any of it.

#[cfg(target_arch = "aarch64")]
mod arm64;
mod memory;
mod regs;
#[cfg(target_arch = "x86_64")]
mod x64;

use std::collections::HashMap;

use crate::bus::RAM_BYTES;
use crate::console::{Console, CYCLES_PER_INSTRUCTION};
#[cfg(target_arch = "aarch64")]
use arm64 as machine;
use machine::{Stubs, Translator, Unit, LARGEST_BLOCK};
use memory::CodeMemory;
#[cfg(target_arch = "x86_64")]
use x64 as machine;

/// Room for translated code, in units: instructions of a machine where all have the same
/// length, or bytes.
const ROOM: usize = (64 << 20) / UNIT;
const UNIT: usize = size_of::<Unit>();
/// Entries of the table: one for every instruction that memory can hold.
const ENTRIES: usize = 8 << 20;

/// Why translated code came back, if not for the time: a round of a loop that only waits
/// is over, or a block's code is not what it was.
const WAITS: u64 = 1;
const STALE: u64 = 2;

/// A block of the console's code, translated.
struct Block {
    code: Vec<Unit>,
    /// Branches to blocks that did not exist yet: the block's address, and the place of
    /// the branch.
    links: Vec<(u32, usize)>,
    /// Instructions of the console in it.
    length: u32,
}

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
    /// `None` where a program may not make code, or for a processor that is too old.
    pub fn new() -> Option<Self> {
        if !machine::ready() {
            return None;
        }
        let mut memory = CodeMemory::new(ROOM)?;
        let (code, stubs) = machine::stubs(&memory::calls());
        memory.write(0, &code);
        let free = code.len();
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
            let mut at = self.table[entry(pc)] as usize / UNIT;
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
        let known = |pc: u32| match table[entry(pc)] {
            0 => None,
            offset => Some(offset as usize / UNIT),
        };
        let block = Translator::new(console, &self.stubs, &known, at).block()?;
        let pc = console.cpu.pc;
        self.memory.write(at, &block.code);
        self.free += block.code.len();
        self.table[entry(pc)] = (at * UNIT) as u32;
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

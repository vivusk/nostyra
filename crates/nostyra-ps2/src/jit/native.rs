//! Translated code for processors that run it from memory.

use std::collections::HashMap;

use super::machine::{self, Stubs, Unit, LARGEST_BLOCK};
use super::memory::{self, CodeMemory, UNIT};
use super::translate::Translator;
use super::{Suspects, Work, INTERPRET, PAGE};
use crate::bus::RAM_BYTES;
use crate::console::Console;

/// Room for translated code, in units: instructions of a machine where all have the same
/// length, or bytes.
const ROOM: usize = (96 << 20) / UNIT;

/// A block of the console's code, translated.
pub struct Block {
    pub code: Vec<Unit>,
    /// Branches to other blocks: the block's address, and the place of the branch.
    pub links: Vec<(u32, usize)>,
    /// The instructions it was made from.
    pub source: Vec<u32>,
}

pub struct Native {
    memory: CodeMemory,
    stubs: Stubs,
    /// Bytes from the start of the code memory to each address's block; 0 leads out.
    table: Vec<u32>,
    /// What each block was made from.
    sources: HashMap<u32, Vec<u32>>,
    /// The blocks that begin in a page of main memory.
    pages: HashMap<u32, Vec<u32>>,
    /// Branches to a block, whether it exists or not.
    links: HashMap<u32, Vec<usize>>,
    first_free: usize,
    free: usize,
    pub work: Work,
}

impl Native {
    /// `None` where a program may not make code.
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
            table: vec![0; RAM_BYTES / 4],
            sources: HashMap::new(),
            pages: HashMap::new(),
            links: HashMap::new(),
            first_free: free,
            free,
            work: Work::default(),
        })
    }

    /// Runs the console's slice.
    pub fn run(&mut self, console: &mut Console) {
        while console.cpu.slice > 0 {
            if !console.jit.suspects.is_empty() {
                let suspects = console.jit.suspects.take();
                self.look_again(console, suspects);
            }
            let pc = console.cpu.pc;
            if pc as usize >= RAM_BYTES || pc & 3 != 0 {
                console.interpret_block();
                continue;
            }
            let mut at = self.table[pc as usize / 4] as usize / UNIT;
            if at == 0 {
                at = self.translate(console, pc);
            }
            let why = self
                .memory
                .enter(self.stubs.enter, at, console, &self.table);
            if why == INTERPRET {
                let start = console.cpu.pc;
                console.interpret_block();
                if console.cpu.pc == start {
                    console.shorten(start);
                }
            }
        }
    }

    /// Makes room for one more piece of code. What was there may be gone afterwards.
    fn make_room(&mut self) {
        if self.free + LARGEST_BLOCK > self.memory.units() {
            self.clear();
        }
    }

    fn translate(&mut self, console: &mut Console, pc: u32) -> usize {
        self.make_room();
        let at = self.free;
        let table = &self.table;
        let known = |pc: u32| match table[pc as usize / 4] {
            0 => None,
            offset => Some(offset as usize / UNIT),
        };
        let block = Translator::new(console, &self.stubs, &known, at).block(pc);
        self.memory.write(at, &block.code);
        self.free += block.code.len();
        self.table[pc as usize / 4] = (at * UNIT) as u32;
        for (goal, place) in block.links {
            self.links.entry(goal).or_default().push(place);
        }
        for &place in self.links.get(&pc).into_iter().flatten() {
            self.memory.write(place, &machine::link(place, at));
        }
        let page = pc / PAGE;
        let last = (pc + block.source.len() as u32 * 4 - 1) / PAGE;
        for page in page..=last {
            console.jit.suspects.watch(page);
            self.pages.entry(page).or_default().push(pc);
        }
        self.work.blocks += 1;
        self.work.instructions += block.source.len() as u64;
        self.work.written += block.code.len() as u64;
        self.sources.insert(pc, block.source);
        at
    }

    /// Drops the blocks in these pages whose code is another one now.
    fn look_again(&mut self, console: &Console, pages: Vec<u32>) {
        for page in pages {
            let Some(blocks) = self.pages.get(&page) else {
                continue;
            };
            let gone: Vec<u32> = blocks
                .iter()
                .copied()
                .filter(|&pc| {
                    self.sources.get(&pc).is_some_and(|source| {
                        source
                            .iter()
                            .zip((pc..).step_by(4))
                            .any(|(&code, pc)| console.code_at(pc) != code)
                    })
                })
                .collect();
            for pc in gone {
                self.drop_block(pc);
            }
        }
    }

    fn drop_block(&mut self, pc: u32) {
        let Some(source) = self.sources.remove(&pc) else {
            return;
        };
        self.table[pc as usize / 4] = 0;
        for &place in self.links.get(&pc).into_iter().flatten() {
            self.memory.write(place, &machine::no_link());
        }
        let last = (pc + source.len() as u32 * 4 - 1) / PAGE;
        for page in pc / PAGE..=last {
            if let Some(blocks) = self.pages.get_mut(&page) {
                blocks.retain(|other| *other != pc);
            }
        }
        self.work.dropped += 1;
    }

    /// Forgets all translated code.
    pub fn clear(&mut self) {
        for (pc, _) in self.sources.drain() {
            self.table[pc as usize / 4] = 0;
        }
        self.pages.clear();
        self.links.clear();
        self.free = self.first_free;
        self.work.cleared += 1;
    }
}

impl Suspects {
    fn take(&mut self) -> Vec<u32> {
        self.any = false;
        let all: Vec<u32> = (0..self.pages.len() as u32)
            .filter(|page| self.pages[*page as usize] == super::Page::Suspect)
            .collect();
        for &page in &all {
            self.pages[page as usize] = super::Page::Code;
        }
        all
    }
}

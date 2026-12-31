//! Translated code for processors that run it from memory.

use std::collections::HashMap;

use super::calls;
use super::known::Known;
use super::machine::{self, Stubs, LARGEST_BLOCK};
use super::memory::{CodeMemory, UNIT};
use super::translate::{Key, Mode, Translator, INTERPRET};
use super::Work;
use crate::console::Console;

/// Room for translated code, in units: instructions of a machine where all have the same
/// length, or bytes.
/// Tests come to its end again and again.
const ROOM: usize = if cfg!(test) { 1 << 18 } else { 64 << 20 } / UNIT;

pub struct Blocks {
    memory: CodeMemory,
    stubs: Stubs,
    /// Places are in bytes here, from the start of the code memory.
    known: Known,
    /// Branches to a block, whether it exists or not.
    links: HashMap<Key, Vec<usize>>,
    first_free: usize,
    free: usize,
    work: Work,
}

impl Blocks {
    /// `None` where a program may not make code.
    pub fn new() -> Option<Self> {
        if !machine::ready() {
            return None;
        }
        let mut memory = CodeMemory::new(ROOM)?;
        let (code, stubs) = machine::stubs(calls::address());
        memory.write(0, &code);
        let free = code.len();
        Some(Self {
            memory,
            stubs,
            known: Known::new(),
            links: HashMap::new(),
            first_free: free,
            free,
            work: Work::default(),
        })
    }

    pub fn work(&self) -> Work {
        self.work
    }

    /// Runs the block at the program counter and what follows, until it comes back. Tells why.
    pub fn enter(&mut self, console: &mut Console) -> u32 {
        if console.memory.covered.is_suspect() {
            self.drop_changed(console);
        }
        let key = Key::new(console.cpu.pc, Mode::of(console.cpu.fpscr));
        let at = match self.known.find(key) {
            Some(at) => at as usize / UNIT,
            None => self.translate(console, key),
        };
        self.work.entered += 1;
        let table = &self.known.table;
        let why = self.memory.enter(self.stubs.enter, at, console, table);
        debug_assert!((1..=INTERPRET).contains(&why));
        why
    }

    fn translate(&mut self, console: &mut Console, key: Key) -> usize {
        if self.free + LARGEST_BLOCK > self.memory.units() {
            self.known.clear(&mut console.memory.parts());
            self.links.clear();
            self.free = self.first_free;
            self.work.cleared += 1;
        }
        let at = self.free;
        let known = &self.known;
        let way = |key: Key| known.is_there(key).map(|at| at as usize / UNIT);
        let stays = |place: u32| known.stays(place);
        let translator = Translator::new(&console.memory.ram, &self.stubs, &way, &stays, at);
        let block = if known.is_hopeless(key) {
            translator.interpreted(key)
        } else {
            translator.block(key)
        };
        self.memory.write(at, &block.code);
        self.free += block.code.len();
        for (goal, place) in block.links {
            self.links.entry(goal).or_default().push(place);
        }
        for &place in self.links.get(&key).into_iter().flatten() {
            self.memory.write(place, &machine::link(place, at));
        }
        self.work.blocks += 1;
        self.work.instructions += block.source.code.len() as u64;
        self.work.written += block.code.len() as u64;
        let place = (at * UNIT) as u32;
        let memory = &mut console.memory.parts();
        self.known.insert(key, place, block.source, memory);
        at
    }

    /// Lets nothing lead to blocks whose code is another one now.
    fn drop_changed(&mut self, console: &mut Console) {
        for (key, _) in self.known.take_changed(&mut console.memory.parts()) {
            for &place in self.links.get(&key).into_iter().flatten() {
                self.memory.write(place, &machine::no_link());
            }
            self.work.dropped += 1;
        }
    }
}

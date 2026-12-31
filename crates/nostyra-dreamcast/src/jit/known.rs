//! What is translated: the blocks, what they were made from, and which of them have to go
//! because somebody wrote there.

use std::collections::{HashMap, HashSet};

use super::translate::{entry, Entry, Key, Source, ENTRIES, MODES, NO_ENTRY};
use crate::code::PIECE;
use crate::memory::{Memory, OPS, RAM};

/// Instructions per piece of memory.
const PER_PIECE: usize = PIECE / 2;
/// How often a block may change before its numbers are loaded like any others, and before it
/// is left to the interpreter.
const UNSTEADY: u32 = 4;
const HOPELESS: u32 = 32;

pub struct Known {
    /// Where the code of each block is, a number that is never 0; and what it was made from.
    blocks: HashMap<Key, (u32, Source)>,
    /// The same for jumps to addresses that only the program knows, as far as there is room.
    pub table: Vec<Entry>,
    /// The blocks that were made from something in a piece of memory.
    pieces: HashMap<u32, Vec<Key>>,
    /// How often blocks had to go.
    drops: HashMap<Key, u32>,
    /// Pieces with numbers that change.
    unsteady: HashSet<u32>,
}

/// The pieces of memory that a block was made from, some more than once.
fn pieces(source: &Source) -> impl Iterator<Item = u32> + '_ {
    let code = (0..source.code.len().div_ceil(PER_PIECE) + 1)
        .map(|i| source.at + i * PER_PIECE)
        .map(|at| at.min(source.at + source.code.len().max(1) - 1) % OPS / PER_PIECE);
    let constants = source
        .constants
        .iter()
        .map(|(place, _)| *place as usize / PIECE);
    code.chain(constants).map(|piece| piece as u32)
}

impl Source {
    fn is_the_same(&self, memory: &Memory<'_>) -> bool {
        let codes = self.code.iter().enumerate();
        let mut codes = codes.map(|(i, &code)| memory.opcode(self.at + i) == code);
        let mut constants = self.constants.iter();
        codes.all(|is_same| is_same)
            && constants.all(|&(place, value)| memory.read32(place) == value)
    }
}

impl Known {
    pub fn new() -> Self {
        Self {
            blocks: HashMap::new(),
            table: vec![NO_ENTRY; MODES * ENTRIES],
            pieces: HashMap::new(),
            drops: HashMap::new(),
            unsteady: HashSet::new(),
        }
    }

    /// Where the block is, if it is translated.
    pub fn find(&mut self, key: Key) -> Option<u32> {
        let place = &mut self.table[entry(key)];
        if place[0] == key.pc() {
            return Some(place[1]);
        }
        let (at, _) = self.blocks.get(&key)?;
        *place = [key.pc(), *at];
        Some(*at)
    }

    pub fn is_there(&self, key: Key) -> Option<u32> {
        self.blocks.get(&key).map(|(at, _)| *at)
    }

    /// Whether the block changes too often to translate it again and again.
    pub fn is_hopeless(&self, key: Key) -> bool {
        self.drops.get(&key).is_some_and(|&drops| drops >= HOPELESS)
    }

    /// Whether a number in main memory is one that stays.
    pub fn stays(&self, place: u32) -> bool {
        !self.unsteady.contains(&(place / PIECE as u32))
    }

    pub fn insert(&mut self, key: Key, at: u32, source: Source, memory: &mut Memory<'_>) {
        if !source.is_interpreted {
            for i in 0..source.code.len() {
                memory.cover((source.at + i) % OPS);
            }
            for &(place, _) in &source.constants {
                memory.cover(place as usize % RAM / 2);
                memory.cover(place as usize % RAM / 2 + 1);
            }
            for piece in pieces(&source) {
                let keys = self.pieces.entry(piece).or_default();
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        self.table[entry(key)] = [key.pc(), at];
        self.blocks.insert(key, (at, source));
    }

    /// Takes the blocks out whose memory has another content now. Gives them, and where they
    /// were.
    pub fn take_changed(&mut self, memory: &mut Memory<'_>) -> Vec<(Key, u32)> {
        let suspects = std::mem::take(&mut memory.covered.suspects);
        let mut gone: Vec<Key> = Vec::new();
        if std::mem::take(&mut memory.covered.is_all_new) {
            let blocks = self.blocks.iter();
            let changed = blocks.filter(|(_, (_, source))| !source.is_the_same(memory));
            gone.extend(changed.map(|(key, _)| *key));
        } else {
            let mut seen = HashSet::new();
            for (first, last) in suspects {
                for piece in first / PER_PIECE as u32..=last / PER_PIECE as u32 {
                    if !seen.insert(piece) {
                        continue;
                    }
                    for key in self.pieces.get(&piece).into_iter().flatten() {
                        let block = self.blocks.get(key);
                        if block.is_some_and(|(_, source)| !source.is_the_same(memory)) {
                            gone.push(*key);
                        }
                    }
                }
            }
        }
        let gone = gone.into_iter();
        gone.filter_map(|key| self.remove(key, memory).map(|at| (key, at)))
            .collect()
    }

    fn remove(&mut self, key: Key, memory: &Memory<'_>) -> Option<u32> {
        let (at, source) = self.blocks.remove(&key)?;
        let place = &mut self.table[entry(key)];
        if place[0] == key.pc() {
            *place = NO_ENTRY;
        }
        for piece in pieces(&source) {
            if let Some(keys) = self.pieces.get_mut(&piece) {
                keys.retain(|other| *other != key);
            }
        }
        let drops = self.drops.entry(key).or_default();
        *drops += 1;
        if *drops >= UNSTEADY {
            let constants = source.constants.iter();
            let changed = constants.filter(|(place, value)| memory.read32(*place) != *value);
            self.unsteady
                .extend(changed.map(|(place, _)| place / PIECE as u32));
        }
        Some(at)
    }

    /// Forgets all blocks, but not what is known about those that change.
    pub fn clear(&mut self, memory: &mut Memory<'_>) {
        self.blocks.clear();
        self.pieces.clear();
        self.table.fill(NO_ENTRY);
        memory.uncover_everything();
    }
}

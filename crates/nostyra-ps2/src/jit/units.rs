//! The translated programs of the vector units: blocks that are found by their address
//! and by what is still under way in the pipelines where they begin.

use std::collections::HashMap;

use super::machine::{self, UnitStubs, LARGEST_BLOCK};
use super::memory::{self, CodeMemory, UNIT};
use super::plan::{Key, Plan};
use super::translate::UnitTranslator;
use super::Work;
use crate::vu::Vu;

/// Room for translated programs, in units.
const ROOM: usize = (48 << 20) / UNIT;

/// Words of the state that a running program keeps outside of the machine's registers.
pub const STATE: usize = 192;
pub const CYCLES: usize = 0;
/// `clip` as the next one finds it.
pub const CLIP: usize = 1;
/// The old value of an integer register, for a branch.
pub const BEFORE: usize = 2;
/// A quotient on its way with its flags, and an elementary function's result.
pub const NEXT_Q: usize = 3;
pub const NEXT_FLAGS: usize = 4;
pub const NEXT_P: usize = 5;
/// Where a branch goes whose delay slot belongs to the next block; all ones: nowhere.
pub const GOAL: usize = 6;
/// What `xtop` and `xitop` give.
pub const TOP: usize = 7;
pub const ITOP: usize = 8;
/// The address that `LOOKUP` means, and that a delay slot goes to.
pub const PLACE: usize = 9;
/// Flags on their way, by the cycles until they show.
pub const MACS: usize = 12;
pub const CLIPS: usize = 18;
/// Flags that this block calculated, by the pair.
pub const OWN_MACS: usize = 24;
pub const OWN_CLIPS: usize = OWN_MACS + super::plan::LONGEST;

/// Why a program came back: it is over; it wants the block behind an exit; or the one at
/// the address in `PLACE`, in the state with the number in the upper half.
pub const DONE: u64 = 0;
pub const EXIT: u64 = 1;
pub const LOOKUP: u64 = 2;

/// A way out of a block to one that may not exist yet.
#[derive(Clone, Copy)]
pub struct Exit {
    pub pc: u32,
    pub key: Key,
    /// The branch to change once it does.
    pub place: usize,
}

/// The blocks for one state of the pipelines, by address; 0: none.
type Table = Box<[u32]>;

/// All blocks made from one content of the program memory.
#[derive(Default)]
pub struct Programs {
    keys: HashMap<Key, usize>,
    pub tables: Vec<Table>,
}

impl Programs {
    pub fn number(&mut self, key: &Key, pairs: usize) -> usize {
        let tables = &mut self.tables;
        *self.keys.entry(*key).or_insert_with(|| {
            tables.push(vec![0; pairs].into_boxed_slice());
            tables.len() - 1
        })
    }
}

pub struct Units {
    memory: CodeMemory,
    pub(super) stubs: UnitStubs,
    /// By unit and content of its program memory.
    programs: HashMap<(usize, u64), Programs>,
    /// The content now, once it is known.
    pub(super) contents: [Option<u64>; 2],
    exits: Vec<Exit>,
    first_free: usize,
    free: usize,
    state: Box<[u32; STATE]>,
    pub work: Work,
}

/// A number that two contents hardly ever share.
fn sum(code: &[u8]) -> u64 {
    code.as_chunks::<8>()
        .0
        .iter()
        .fold(0x9E37_79B9_7F4A_7C15, |sum, b| {
            let pair = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
            let mixed = (sum ^ pair).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
            mixed ^ mixed >> 32
        })
}

impl Units {
    pub fn new() -> Option<Self> {
        if !machine::ready() {
            return None;
        }
        let mut memory = CodeMemory::new(ROOM)?;
        let (code, stubs) = machine::unit_stubs(&memory::calls());
        memory.write(0, &code);
        let free = code.len();
        Some(Self {
            memory,
            stubs,
            programs: HashMap::new(),
            contents: [None; 2],
            exits: Vec::new(),
            first_free: free,
            free,
            state: Box::new([0; STATE]),
            work: Work::default(),
        })
    }

    /// Runs a program from pair `pc` to its end. Gives the cycles it took.
    pub fn run(
        &mut self,
        unit: usize,
        vu: &mut Vu,
        pc: u32,
        kick: &mut dyn FnMut(&mut Vu, u32),
    ) -> u32 {
        vu.look_at_code();
        let content = *self.contents[unit].get_or_insert_with(|| {
            // What the flags are kept for counts as well.
            sum(&vu.code) ^ u64::from(vu.looks_at_mac) ^ u64::from(vu.looks_at_status) << 1
        });
        let mut programs = self.programs.remove(&(unit, content)).unwrap_or_default();
        self.state[CYCLES] = 0;
        self.state[CLIP] = vu.reg.clip;
        (self.state[TOP], self.state[ITOP]) = (vu.top, vu.itop);
        let last = (vu.code.len() / 8 - 1) as u32;
        let mut at = self.find(vu, &mut programs, pc & last, &Key::default());
        loop {
            let why = self
                .memory
                .run_unit(self.stubs.enter, at, vu, &mut self.state, kick);
            let number = (why >> 32) as usize;
            match why & 3 {
                EXIT => {
                    let Exit { pc, key, place } = self.exits[number];
                    let cleared = self.work.cleared;
                    at = self.find(vu, &mut programs, pc, &key);
                    if self.work.cleared == cleared {
                        self.memory.write(place, &machine::link(place, at));
                    }
                }
                LOOKUP => {
                    let key = programs.keys.iter().find(|(_, n)| **n == number);
                    let key = key.map_or(Key::default(), |(key, _)| *key);
                    at = self.find(vu, &mut programs, self.state[PLACE] & last, &key);
                }
                _ => break,
            }
        }
        self.programs.insert((unit, content), programs);
        self.state[CYCLES]
    }

    /// The block at `pc`, translated now if it has to be.
    fn find(&mut self, vu: &mut Vu, programs: &mut Programs, pc: u32, key: &Key) -> usize {
        if self.free + LARGEST_BLOCK > self.memory.units() {
            self.programs.clear();
            self.exits.clear();
            *programs = Programs::default();
            self.free = self.first_free;
            self.work.cleared += 1;
        }
        let pairs = vu.code.len() / 8;
        let number = programs.number(key, pairs);
        let known = programs.tables[number][pc as usize];
        if known != 0 {
            return known as usize / UNIT;
        }
        let plan = Plan::new(vu, pc, key);
        let at = self.free;
        let block =
            UnitTranslator::new(vu, &self.stubs, programs, &mut self.exits, at).block(&plan);
        self.memory.write(at, &block);
        self.free += block.len();
        programs.tables[number][pc as usize] = (at * UNIT) as u32;
        self.work.blocks += 1;
        self.work.instructions += plan.steps.len() as u64;
        self.work.written += block.len() as u64;
        at
    }
}

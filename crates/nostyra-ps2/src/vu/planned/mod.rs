//! Runs programs by plans that are made once and kept: which actions a stretch of a
//! program consists of, each with a function of its own, and what has to land between
//! them. `run` finds all that out again for every pair; what comes out is the same, bit
//! for bit. For machines on which nothing may be translated.

mod actions;
mod build;

use std::collections::HashMap;

use super::plan::{Key, LONGEST};
use super::run::{Kick, LONGEST_RUN};
use super::Vu;

/// Runs of a content of the program memory before plans are made of it.
const PATIENCE: u32 = if cfg!(test) { 0 } else { 2 };
/// With more actions than that in store, all are forgotten.
const MOST_ACTIONS: usize = 1 << 19;
/// No branch was taken.
const NOWHERE: u32 = u32::MAX;

/// What a running program keeps outside of the unit.
struct Flight<'a> {
    /// Where the last branch goes, or `NOWHERE`; one whose delay slot belongs to the next
    /// block leaves it in `goal`.
    taken: u32,
    goal: u32,
    /// Quotient with its flags, and result of an elementary function, on their way.
    q: u32,
    q_flags: u32,
    p: u32,
    /// `clip` as the next one finds it.
    clip: u32,
    /// The old value of an integer register, for a branch.
    before: u32,
    /// A vector register's value before the upper instruction, and after it.
    old: super::Vector,
    new: super::Vector,
    /// Flags on their way: those from before the block by the cycles until they show,
    /// behind them the block's own by the pair.
    macs: [u32; OWN + LONGEST],
    clips: [u32; OWN + LONGEST],
    kick: &'a mut dyn FnMut(&mut Vu, Kick),
}

/// Where in `Flight` the flags of the block's own pairs begin.
const OWN: usize = 8;

type Run = for<'a, 'b> fn(&'a mut Vu, &'a mut Flight<'b>, &'a Action);

/// One thing to do, and with what: the meaning is up to the function.
#[derive(Clone, Copy)]
struct Action {
    run: Run,
    word: u32,
    d: u8,
    s: u8,
    t: u8,
    more: u8,
}

/// Where a block goes on.
#[derive(Clone, Copy)]
struct Exit {
    pc: u32,
    /// The state of the pipelines there, as its place in `Blocks::keys`.
    key: u32,
    /// The block, once it is there.
    block: Option<u32>,
}

struct Block {
    actions: Box<[Action]>,
    cycles: u32,
    /// The program is over here, or it may have run for too long.
    over: bool,
    looks_at_time: bool,
    /// Moves flags that show later to where the next block finds them.
    keep: Box<[Action]>,
    /// Lets everything under way arrive.
    finish: Box<[Action]>,
    /// Behind the block, and where its branch goes if that is known.
    after: Exit,
    branch: Option<Exit>,
    /// For a goal from a register: the state of the pipelines there.
    any: u32,
    /// The first pair is the delay slot of a branch before the block.
    waiting: bool,
}

/// All blocks made from one content of the program memory.
#[derive(Default)]
struct Blocks {
    numbers: HashMap<Key, u32>,
    keys: Vec<Key>,
    /// By key and address; 0: none.
    places: Vec<Box<[u32]>>,
    all: Vec<Block>,
    runs: u32,
}

#[derive(Default)]
pub struct Programs {
    contents: HashMap<u64, Blocks>,
    /// The content now, once it is known.
    now: Option<u64>,
    actions: usize,
}

impl Programs {
    pub fn content_changed(&mut self) {
        self.now = None;
    }
}

/// A number that two contents hardly ever share.
pub fn sum(code: &[u8]) -> u64 {
    let pairs = code.as_chunks::<8>().0.iter();
    pairs.fold(0x9E37_79B9_7F4A_7C15, |sum, pair| {
        let mixed = (sum ^ u64::from_le_bytes(*pair)).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        mixed ^ mixed >> 32
    })
}

impl Blocks {
    fn number(&mut self, key: &Key, pairs: usize) -> u32 {
        *self.numbers.entry(*key).or_insert_with(|| {
            self.keys.push(*key);
            self.places.push(vec![0; pairs].into_boxed_slice());
            self.places.len() as u32 - 1
        })
    }

    /// The place of the block at `pc`, made now if it has to be.
    fn find(&mut self, vu: &mut Vu, key: u32, pc: u32, actions: &mut usize) -> u32 {
        let known = self.places[key as usize][pc as usize];
        if known != 0 {
            return known - 1;
        }
        let block = self.build(vu, key, pc);
        *actions += block.actions.len();
        self.all.push(block);
        let place = self.all.len() as u32;
        self.places[key as usize][pc as usize] = place;
        place - 1
    }
}

impl Vu {
    /// Does what `run` does.
    pub fn run_planned(&mut self, pc: u32, kick: &mut dyn FnMut(&mut Vu, Kick)) -> u32 {
        self.look_at_code();
        // Away while the program runs.
        let mut programs = std::mem::take(&mut self.planned);
        let content = *programs.now.get_or_insert_with(|| {
            // What the flags are kept for counts as well.
            sum(&self.code) ^ u64::from(self.looks_at_mac) ^ u64::from(self.looks_at_status) << 1
        });
        if programs.actions > MOST_ACTIONS {
            programs.contents.clear();
            programs.actions = 0;
        }
        let blocks = programs.contents.entry(content).or_default();
        let cycles = if blocks.runs != PATIENCE {
            blocks.runs += 1;
            self.run(pc, kick)
        } else {
            self.run_blocks(blocks, &mut programs.actions, pc, kick)
        };
        self.planned = programs;
        cycles
    }

    fn run_blocks(
        &mut self,
        blocks: &mut Blocks,
        actions: &mut usize,
        pc: u32,
        kick: &mut dyn FnMut(&mut Vu, Kick),
    ) -> u32 {
        let pairs = self.code.len() / 8;
        let last = pairs as u32 - 1;
        let mut flight = Flight {
            taken: NOWHERE,
            goal: NOWHERE,
            q: 0,
            q_flags: 0,
            p: 0,
            clip: self.reg.clip,
            before: 0,
            old: [0; 4],
            new: [0; 4],
            macs: [0; OWN + LONGEST],
            clips: [0; OWN + LONGEST],
            kick,
        };
        let mut cycles = 0;
        let start = blocks.number(&Key::default(), pairs);
        let mut at = blocks.find(self, start, pc & last, actions);
        loop {
            let block = &blocks.all[at as usize];
            // The block's first pair may be a branch itself, with a goal of its own.
            flight.taken = if block.waiting { flight.goal } else { NOWHERE };
            let waited = flight.taken;
            for action in &block.actions {
                (action.run)(self, &mut flight, action);
            }
            if block.waiting {
                flight.taken = waited;
            }
            cycles += block.cycles;
            if block.over || block.looks_at_time && cycles > LONGEST_RUN {
                for action in &block.finish {
                    (action.run)(self, &mut flight, action);
                }
                self.reg.pc = if flight.taken == NOWHERE {
                    block.after.pc
                } else {
                    flight.taken
                };
                return cycles;
            }
            for action in &block.keep {
                (action.run)(self, &mut flight, action);
            }
            let (exit, is_branch) = match block.branch {
                _ if flight.taken == NOWHERE => (block.after, false),
                Some(exit) => (exit, true),
                None => {
                    at = blocks.find(self, block.any, flight.taken, actions);
                    continue;
                }
            };
            at = match exit.block {
                Some(next) => next,
                None => {
                    let next = blocks.find(self, exit.key, exit.pc, actions);
                    let block = &mut blocks.all[at as usize];
                    let exit = match &mut block.branch {
                        Some(exit) if is_branch => exit,
                        _ => &mut block.after,
                    };
                    exit.block = Some(next);
                    next
                }
            };
        }
    }
}

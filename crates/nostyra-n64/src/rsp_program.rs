//! The program of the RSP: its instruction memory, decoded, and cut into blocks.
//!
//! A block goes from anywhere up to a jump with its slot, or to an instruction that reaches
//! the rest of the machine. Where it ends depends on the opcodes only, never on what was
//! decoded before, so that a loaded state goes on exactly like the original.

use crate::rsp_op::{decode, Kind, Op, Traits};

pub const WORDS: usize = 1024;
/// The longest block, without the slot of its jump.
const LONGEST: usize = 32;

#[derive(Clone, Copy, Default)]
pub struct Block {
    /// 0: not known yet.
    pub length: u8,
    /// Cycles.
    pub cost: u8,
    /// The last instruction but one is a jump.
    pub has_slot: bool,
    /// The last instruction is one for the rest of the machine.
    pub stops: bool,
}

/// Some games change parts of their program hundreds of times per picture, but go back and
/// forth between a few versions. So many are kept.
const VERSIONS: usize = 16;

/// One content of the instruction memory.
pub struct Version {
    memory: [u8; 4096],
    sum: u64,
    /// When it was left.
    left: u64,
    ops: [Op; WORDS],
    blocks: [Block; WORDS],
}

pub struct Program {
    /// The bytes in the order of the console.
    pub memory: [u8; 4096],
    /// Lines, as bits, that were written since `now` was right.
    changed: u64,
    /// The numbers of all lines, and their sum.
    sums: [u64; LINES],
    sum: u64,
    now: Box<Version>,
    others: Vec<Box<Version>>,
    changes: u64,
}

/// Changes are told apart in lines of 64 bytes.
const LINE: usize = 64;
const LINES: usize = 4096 / LINE;

/// A number for one line at its place.
fn sum_line(line: &[u8; LINE], n: usize) -> u64 {
    let eights = line.as_chunks::<8>().0;
    eights.iter().fold(n as u64 + 1, |all, eight| {
        (all ^ u64::from_le_bytes(*eight))
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(29)
    })
}

fn opcode(memory: &[u8; 4096], index: usize) -> u32 {
    u32::from_be_bytes(memory.as_chunks().0[index & (WORDS - 1)])
}

impl Program {
    pub fn new() -> Self {
        let memory = [0; 4096];
        Self {
            memory,
            changed: u64::MAX,
            sums: [0; LINES],
            sum: 0,
            now: Version::new(&memory, 0),
            others: Vec::new(),
            changes: 0,
        }
    }

    /// To be called after every change of the memory.
    pub fn is_written(&mut self, at: usize, length: usize) {
        for line in at / LINE..=(at + length - 1) / LINE {
            self.changed |= 1 << (line % LINES);
        }
    }

    /// What is in the memory now, decoded.
    pub fn version(&mut self) -> &mut Version {
        if self.changed != 0 {
            self.find_version();
        }
        &mut self.now
    }

    #[inline(never)]
    fn find_version(&mut self) {
        for (n, line) in self.memory.as_chunks().0.iter().enumerate() {
            if self.changed >> n & 1 != 0 {
                let new = sum_line(line, n);
                let old = std::mem::replace(&mut self.sums[n], new);
                self.sum = self.sum.wrapping_sub(old).wrapping_add(new);
            }
        }
        self.changed = 0;
        let sum = self.sum;
        let memory = &self.memory;
        let fits = |version: &Version| version.sum == sum && version.memory == *memory;
        if fits(&self.now) {
            return;
        }
        self.changes += 1;
        self.now.left = self.changes;
        if let Some(known) = self.others.iter_mut().find(|version| fits(version)) {
            std::mem::swap(&mut self.now, known);
            return;
        }
        let last = std::mem::replace(&mut self.now, Version::new(memory, sum));
        if self.others.len() < VERSIONS - 1 {
            self.others.push(last);
        } else if let Some(oldest) = self.others.iter_mut().min_by_key(|version| version.left) {
            *oldest = last;
        }
    }
}

impl Version {
    fn new(memory: &[u8; 4096], sum: u64) -> Box<Self> {
        Box::new(Self {
            memory: *memory,
            sum,
            left: 0,
            ops: [Op::UNDECODED; WORDS],
            blocks: [Block::default(); WORDS],
        })
    }

    /// The instructions from an index on, as many as the block has.
    #[inline(always)]
    pub fn ops(&self, index: usize, block: Block) -> &[Op] {
        &self.ops[index..index + usize::from(block.length)]
    }

    #[inline(always)]
    pub fn block(&mut self, index: usize) -> Block {
        let block = self.blocks[index];
        if block.length == 0 {
            return self.find_block(index);
        }
        block
    }

    /// Only the instruction in the slot of a jump.
    pub fn slot(&mut self, index: usize) -> Block {
        Block {
            length: 1,
            cost: self.cost(index),
            has_slot: false,
            stops: self.decode(index).kind.stops(),
        }
    }

    fn decode(&mut self, index: usize) -> Op {
        if self.ops[index].kind == Kind::Undecoded {
            self.ops[index] = decode(opcode(&self.memory, index), index as u32);
        }
        self.ops[index]
    }

    /// 0 if it runs together with the one before.
    fn cost(&self, index: usize) -> u8 {
        let traits = Traits::new(opcode(&self.memory, index));
        let time = 1 + u8::from(traits.jumps);
        if index == 0 {
            return time;
        }
        let before = Traits::new(opcode(&self.memory, index - 1));
        // Pairs are told by looking at two neighbours, from an even address on.
        let runs_with_last = index & 1 != 0 && before.pairs_with(&traits);
        // Results of vector instructions take four cycles.
        let waits = before.is_vector && traits.is_vector && before.writes & traits.reads != 0;
        time - u8::from(runs_with_last) + if waits { 2 } else { 0 }
    }

    #[inline(never)]
    fn find_block(&mut self, start: usize) -> Block {
        let memory = self.memory;
        let jumps = |index| Traits::new(opcode(&memory, index)).jumps;
        let mut block = Block::default();
        for index in start..WORDS.min(start + LONGEST) {
            let op = self.decode(index);
            block.length += 1;
            block.cost += self.cost(index);
            block.stops = op.kind.stops();
            if jumps(index) {
                if index + 1 < WORDS {
                    let slot = self.decode(index + 1);
                    if !slot.kind.stops() && !jumps(index + 1) {
                        block.has_slot = true;
                        block.length += 1;
                        block.cost += self.cost(index + 1);
                    }
                }
                break;
            }
            if block.stops {
                break;
            }
        }
        self.blocks[start] = block;
        block
    }
}

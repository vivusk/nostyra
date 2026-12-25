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

/// An opcode at a place, decoded.
#[derive(Clone, Copy)]
struct Known {
    opcode: u32,
    index: u32,
    op: Op,
    traits: Traits,
}

/// Programs change parts of themselves all the time, some hundreds of times per picture. This
/// many opcodes are kept from before.
const KNOWN: usize = 4096;

pub struct Program {
    /// The bytes in the order of the console.
    pub memory: [u8; 4096],
    ops: Box<[Op; WORDS]>,
    traits: Box<[Traits; WORDS]>,
    blocks: Box<[Block; WORDS]>,
    known: Vec<Known>,
}

impl Program {
    pub fn new() -> Self {
        let nothing = Known {
            opcode: 0,
            index: 0,
            op: decode(0, 0),
            traits: Traits::new(0),
        };
        Self {
            memory: [0; 4096],
            ops: Box::new([Op::UNDECODED; WORDS]),
            traits: Box::new([Traits::new(0); WORDS]),
            blocks: Box::new([Block::default(); WORDS]),
            known: vec![nothing; KNOWN],
        }
    }

    fn opcode(&self, index: usize) -> u32 {
        let at = (index & (WORDS - 1)) * 4;
        u32::from_be_bytes(std::array::from_fn(|n| self.memory[at + n]))
    }

    /// Something new was written.
    pub fn forget(&mut self, at: usize, length: usize) {
        let first = at / 4;
        let last = (at + length).div_ceil(4).min(WORDS);
        self.ops[first..last].fill(Op::UNDECODED);
        // The cost of an instruction depends on the one before it, and blocks that reach
        // into the new part start before it.
        let end = (last + 1).min(WORDS);
        self.blocks[first.saturating_sub(LONGEST + 1)..end].fill(Block::default());
    }

    pub fn forget_all(&mut self) {
        self.forget(0, self.memory.len());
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
        let op = self.decode(index);
        Block {
            length: 1,
            cost: self.cost(index),
            has_slot: false,
            stops: op.kind.stops(),
        }
    }

    fn decode(&mut self, index: usize) -> Op {
        let op = self.ops[index];
        if op.kind != Kind::Undecoded {
            return op;
        }
        let opcode = self.opcode(index);
        let hash = (opcode ^ opcode >> 15).wrapping_add(index as u32 * 5);
        let known = &mut self.known[hash as usize % KNOWN];
        if (known.opcode, known.index) != (opcode, index as u32) {
            *known = Known {
                opcode,
                index: index as u32,
                op: decode(opcode, index as u32),
                traits: Traits::new(opcode),
            };
        }
        self.ops[index] = known.op;
        self.traits[index] = known.traits;
        known.op
    }

    /// 0 if it runs together with the one before. Both have to be decoded.
    fn cost(&self, index: usize) -> u8 {
        let traits = &self.traits[index];
        let Some(before) = index.checked_sub(1).map(|before| {
            // It may be from before a change that left this one as it is.
            if self.ops[before].kind == Kind::Undecoded {
                Traits::new(self.opcode(before))
            } else {
                self.traits[before]
            }
        }) else {
            return 1 + u8::from(traits.jumps);
        };
        // Pairs are told by looking at two neighbours, from an even address on.
        let runs_with_last = index & 1 != 0 && before.pairs_with(traits);
        // Results of vector instructions take four cycles.
        let waits = before.is_vector && traits.is_vector && before.writes & traits.reads != 0;
        u8::from(!runs_with_last) + u8::from(traits.jumps) + if waits { 2 } else { 0 }
    }

    #[inline(never)]
    fn find_block(&mut self, start: usize) -> Block {
        let mut block = Block::default();
        for index in start..WORDS.min(start + LONGEST) {
            let op = self.decode(index);
            block.length += 1;
            block.cost += self.cost(index);
            block.stops = op.kind.stops();
            if self.traits[index].jumps {
                if index + 1 < WORDS {
                    let slot = self.decode(index + 1);
                    if !slot.kind.stops() && !self.traits[index + 1].jumps {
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

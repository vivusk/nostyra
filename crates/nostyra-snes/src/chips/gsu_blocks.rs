//! Decoded GSU code, kept as runs of steps that follow each other.
//!
//! Only code from the ROM is kept: it never changes, so neither do the steps.

use crate::chips::gsu_decoder::{Action, Step, LONGEST_STEP};

const SLOTS: usize = 8192;
/// Longest block. Longer ones would mostly hold steps behind a taken branch.
const MOST_STEPS: usize = 16;
/// Steps kept before starting afresh.
const CAPACITY: usize = 0xF000;

#[derive(Clone, Copy, Default)]
struct Block {
    /// Bank and address of its first step, plus one: zero is an empty slot.
    tag: u32,
    start: u16,
    count: u16,
}

#[derive(Default)]
pub(super) struct Blocks {
    slots: Vec<Block>,
    steps: Vec<Step>,
    /// What was left of the block the GSU stopped in when its time was up.
    rest: Block,
}

impl Blocks {
    /// The steps from `pc` on, decoded from the bytes `code` returns if they are new. Empty
    /// if the first one is not a step but work for the interpreter.
    #[inline(always)]
    pub fn at(&mut self, bank: u8, pc: u16, code: impl Fn(u16) -> u8) -> &[Step] {
        let tag = Self::tag(bank, pc);
        let slot = (usize::from(pc) ^ usize::from(bank) << 7) & (SLOTS - 1);
        let mut block = self.slots.get(slot).copied().unwrap_or_default();
        if block.tag != tag {
            block = self.rest;
            if block.tag != tag {
                block = self.add(tag, slot, pc, &code);
            }
        }
        let start = usize::from(block.start);
        self.steps
            .get(start..start + usize::from(block.count))
            .unwrap_or_default()
    }

    fn tag(bank: u8, pc: u16) -> u32 {
        (u32::from(bank) << 16 | u32::from(pc)) + 1
    }

    /// Keeps the block at `block_pc` without its first `skipped` steps as the ones to go on with at
    /// `pc`, so that they do not have to be decoded again from there.
    #[inline(always)]
    pub fn suspend(&mut self, bank: u8, block_pc: u16, pc: u16, skipped: usize) {
        let slot = (usize::from(block_pc) ^ usize::from(bank) << 7) & (SLOTS - 1);
        let mut block = self.slots.get(slot).copied().unwrap_or_default();
        if block.tag != Self::tag(bank, block_pc) {
            block = self.rest;
        }
        if block.tag == Self::tag(bank, block_pc) && skipped <= usize::from(block.count) {
            self.rest = Block {
                tag: Self::tag(bank, pc),
                start: block.start + skipped as u16,
                count: block.count - skipped as u16,
            };
        }
    }

    #[cold]
    #[inline(never)]
    fn add(&mut self, tag: u32, slot: usize, pc: u16, code: &impl Fn(u16) -> u8) -> Block {
        if self.slots.is_empty() || self.steps.len() + MOST_STEPS + 1 > CAPACITY {
            self.slots.clear();
            self.slots.resize(SLOTS, Block::default());
            self.steps.clear();
            self.steps.reserve_exact(CAPACITY);
            self.rest = Block::default();
        }
        let start = self.steps.len();
        let decode = |at: u16| {
            let bytes: [u8; LONGEST_STEP] =
                std::array::from_fn(|i| code(at.wrapping_add(i as u16)));
            Step::decode(bytes, at)
        };
        let mut step = decode(pc);
        while step.action != Action::Slow && self.steps.len() - start < MOST_STEPS {
            let next = decode(step.after);
            step.has_slot = next.fits_slot();
            self.steps.push(step);
            if step.action.always_jumps() {
                if step.has_slot {
                    self.steps.push(next);
                }
                break;
            }
            step = next;
        }
        let block = Block {
            tag,
            start: start as u16,
            count: (self.steps.len() - start) as u16,
        };
        self.slots[slot] = block;
        block
    }
}

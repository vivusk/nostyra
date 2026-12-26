//! Decoded code.
//!
//! A run goes from any instruction to the next jump, or to the end of its page. Every
//! instruction knows how long the rest of its run takes, so the main loop adds up time only
//! where a run begins.
//!
//! How code is cut into runs is not visible to programs. The clock is always the sum of what
//! the instructions cost, and events are looked at only after a jump that goes somewhere else, at
//! the end of a page, and in the system's functions: a branch that is not taken is no such place,
//! even if it leaves out the instruction behind it. A different way to run code, such as a
//! compiler, can do exactly the same.

use crate::decode::{decode, is_prefix, is_vector, jump, Behind};
use crate::memory::{Memory, CODE, OPS, PIECE};
use crate::op::{cost, kind, Op, REST_AT};
use crate::pairs;

/// Instructions per page.
pub const PAGE: usize = 1024;

/// `jr ra`.
const RETURN: u32 = 0x03E0_0008;

/// So many instructions before one of the vector unit are looked at for a prefix.
pub const PREFIX_REACH: usize = 8;

/// How far the numbers of late jumps are from those of the others.
const LATE: u16 = kind::BeqLate - kind::Beq;

fn is_jump(op: Op) -> bool {
    op.kind() == kind::Slot
}

fn ends_run(kind: u16) -> bool {
    matches!(kind, kind::Beq..=kind::PageEnd)
}

/// What an instruction costs. A prefix changes the kind, but not this.
pub fn cost_of(opcode: u32, op: Op) -> u32 {
    if op.kind() == kind::Vfpu {
        cost(decode(opcode, false).kind())
    } else {
        cost(op.kind())
    }
}

impl Memory<'_> {
    /// Whether an instruction of the vector unit at `at` may be changed by one before it. This
    /// depends on the code in memory alone, never on where a run began. Says yes too often
    /// rather than too rarely.
    pub fn has_prefix(&self, at: usize) -> bool {
        for before in (at.saturating_sub(PREFIX_REACH)..at).rev() {
            let opcode = self.opcode(before);
            if is_vector(opcode) {
                return is_prefix(opcode);
            }
        }
        false
    }

    /// Decodes an instruction, together with the prefix that may be before it.
    fn decode_with_prefix(&mut self, at: usize) -> Op {
        let opcode = self.opcode(at);
        if !is_vector(opcode) {
            return decode(opcode, false);
        }
        // What is there now belongs to it.
        self.marks[at.saturating_sub(PREFIX_REACH) * 4 / PIECE] |= CODE;
        decode(opcode, self.has_prefix(at))
    }

    /// Decodes the run that begins at `at`.
    #[inline(never)]
    pub fn decode_run(&mut self, at: usize) {
        let page_end = (at | (PAGE - 1)) + 1;
        let mut end = at;
        loop {
            let opcode = self.opcode(end);
            let mut op = self.decode_with_prefix(end);
            let mut costs = cost_of(opcode, op);
            let is_last = end + 1 == page_end;
            let mut takes_two = false;
            if is_last {
                // It is decoded again when it runs, with whatever is on the next page.
                op = Op::new(kind::PageEnd, 0, 0, 0, 0);
                costs = cost(kind::PageEnd);
            } else if is_jump(op) {
                let behind = self.opcode(end + 1);
                let slot = decode(behind, false);
                if opcode == RETURN && slot.kind() == kind::Syscall {
                    op = slot.with_kind(kind::Call);
                    costs = cost(kind::Call);
                }
                match jump(opcode, behind, end) {
                    _ if op.kind() == kind::Call => {}
                    Some((better, Behind::Nothing)) => {
                        costs = cost(better.kind()) + cost(kind::Nop);
                        op = better;
                    }
                    Some((better, Behind::First)) => {
                        let late = cost(better.kind());
                        let late_op = better.with_kind(better.kind() + LATE);
                        self.ops[end + 1] = late_op.0 | u64::from(late) << REST_AT;
                        op = slot;
                        costs = cost(slot.kind());
                        takes_two = true;
                    }
                    _ => costs += cost_of(behind, slot),
                }
            }
            self.ops[end] = op.0 | u64::from(costs) << REST_AT;
            self.marks[end * 4 / PIECE] |= CODE;
            end += 1;
            if takes_two {
                self.marks[end * 4 / PIECE] |= CODE;
                end += 1;
                break;
            }
            if is_last || ends_run(op.kind()) {
                break;
            }
        }
        // What is behind the last one belongs to it, too.
        self.marks[end % OPS * 4 / PIECE] |= CODE;
        let mut rest = 0;
        for op in self.ops[at..end].iter_mut().rev() {
            // What follows may be known from an earlier run. It gets the same number again.
            rest += *op >> REST_AT;
            *op = *op << (64 - REST_AT) >> (64 - REST_AT) | rest << REST_AT;
        }
        pairs::join(&mut self.ops[at..end]);
    }
}

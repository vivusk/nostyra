//! Decoded code.
//!
//! A run goes from any instruction to the next jump, or to the end of its page. Every
//! instruction knows how long the rest of its run takes, so the main loop adds up time only
//! where a run begins: the clock is ahead by [`Op::rest`] of the instruction that is next.
//!
//! How code is cut into runs is not visible to programs. The clock is always the sum of what
//! the instructions cost, and events are looked at only after a jump that is taken or has a
//! slot, at the end of a page, and behind instructions that load or store outside of main
//! memory. A different way to run
//! code, such as a compiler, can do exactly the same.

use crate::decode::decode;
use crate::memory::{Memory, OPS, RAM};
use crate::op::{cost, ends_run, has_slot, kind, looks_at_events, Op, REST_AT};
use crate::pairs;

/// Instructions per page.
pub const PAGE: usize = 0x800;
/// Bytes that share a mark.
pub const PIECE: usize = 64;
pub const PIECES: usize = RAM / PIECE;

/// Puts one instruction in the place of each ROTCL that begins a row of division steps. The
/// others stay, for whoever jumps right to them. The time is that of all of them, as before.
fn join_divisions(ops: &mut [u64]) {
    let mut at = 0;
    while at + 1 < ops.len() {
        let step = |at: usize| -> Option<[usize; 3]> {
            let (first, second) = (Op(*ops.get(at)?), Op(*ops.get(at + 1)?));
            let is_step = first.kind() == kind::Rotcl && second.kind() == kind::Div1;
            let registers = [second.n(), second.m(), first.n()];
            let [n, m, low] = registers;
            (is_step && n != m && n != low && m != low).then_some(registers)
        };
        let Some(registers) = step(at) else {
            at += 1;
            continue;
        };
        let same = |count: &usize| step(at + 2 * count) == Some(registers);
        let count = (1..200).take_while(same).count() + 1;
        let [n, m, low] = registers.map(|register| register as u32);
        let joined = Op::new(kind::Divide, n, m, (low | (count as u32) << 4) as i32);
        ops[at] = joined.0 | Op(ops[at]).rest() << REST_AT;
        at += 2 * count;
    }
}

impl Memory<'_> {
    pub fn opcode(&self, at: usize) -> u16 {
        let place = at % OPS * 2;
        u16::from_le_bytes([self.ram[place], self.ram[place + 1]])
    }

    /// Decodes the run that begins at `at`.
    #[inline(never)]
    pub fn decode_run(&mut self, at: usize) {
        let page_end = (at | (PAGE - 1)) + 1;
        let mut end = at;
        loop {
            let opcode = self.opcode(end);
            let mut op = decode(opcode, self.opcode(end + 1));
            let mut costs = cost(op.kind());
            let is_last = end + 1 == page_end;
            let stops = ends_run(op.kind());
            if has_slot(op.kind()) {
                costs += cost(op.slot().kind());
            } else if is_last && !looks_at_events(op.kind()) {
                // It is decoded again when it runs.
                op = Op::new(kind::PageEnd, 0, 0, 0);
            }
            self.ops[end] = op.0 | u64::from(costs) << REST_AT;
            self.marks[end * 2 / PIECE] = 1;
            end += 1;
            if stops || is_last {
                break;
            }
        }
        // The slot of the last one belongs to it, too.
        self.marks[end % OPS * 2 / PIECE] = 1;
        let mut rest = 0;
        for op in self.ops[at..end].iter_mut().rev() {
            // What follows may be known from an earlier run. It gets the same number again.
            rest += *op >> REST_AT;
            *op = *op << (64 - REST_AT) >> (64 - REST_AT) | rest << REST_AT;
        }
        join_divisions(&mut self.ops[at..end]);
        pairs::join(&mut self.ops[at..end]);
    }

    /// Something new was written to a piece with a mark. True if decoded code has changed.
    #[inline(never)]
    pub fn forget(&mut self, place: usize, size: usize) -> bool {
        // The instruction before may have the first one in its slot.
        let first = (place / 2).saturating_sub(1);
        let last = ((place + size - 1) / 2).min(OPS - 1);
        if self.ops[first..=last].iter().all(|&op| op == 0) {
            return false;
        }
        // All runs that reach this place begin on its page, or have their slot there.
        for page in first / PAGE..=last / PAGE {
            let start = page * PAGE;
            let end = (start + PAGE - 1).min(last);
            self.ops[start..=end].fill(0);
        }
        true
    }

    /// The same for a larger transfer.
    pub fn forget_range(&mut self, place: usize, size: usize) -> bool {
        let mut has_changed = false;
        for piece in place / PIECE..(place + size).div_ceil(PIECE) {
            if self.marks[piece] != 0 {
                has_changed |= self.forget(piece * PIECE, PIECE);
                self.marks[piece] = 0;
            }
        }
        has_changed
    }

    pub fn forget_everything(&mut self) {
        for piece in 0..PIECES {
            if std::mem::take(&mut self.marks[piece]) != 0 {
                self.ops[piece * PIECE / 2..][..PIECE / 2].fill(0);
            }
        }
    }
}

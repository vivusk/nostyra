//! Decoded code, and the timing of the caches.
//!
//! Programs run in blocks: from where a jump leads to, up to the next jump. Where a block
//! ends depends only on the opcodes, never on what happens to be decoded already, so that a
//! loaded state goes on exactly like the original.
//!
//! The caches only count for timing. What runs, and what is read, is always what is in
//! memory.

use crate::memory::{mark, Ram, PAGE, RAM};
use crate::op::{cycles, decode, ends_block, is_jump, waits_for_load, Kind, Op};

const RAM_OPS: usize = RAM / 4;
/// Room for code that is not in RAM, or that a page border cuts apart.
pub const ELSEWHERE: usize = RAM_OPS;
const OPS: usize = RAM_OPS + 64;

/// The longest block, without the slot of its jump, and what it may cost.
const LONGEST: usize = 32;
const COSTLIEST: u32 = 900;
/// No block looks at more of RAM than this.
pub const LONGEST_BYTES: usize = (LONGEST + 2) * 4;

/// The smallest piece of RAM that is told apart for code.
const PIECE: usize = 64;

struct Decoded {
    /// See [`Op::bits`].
    ops: Box<[u64; OPS]>,
    /// Per instruction, the block that starts there: length in the lower six bits, cost in
    /// cycles above. 0: not known yet.
    blocks: Box<[u16; OPS]>,
    pieces: Box<[bool; RAM / PIECE]>,
}

pub struct Code {
    now: Decoded,
    /// The same for the other value of `full_fpu`. Some games change it a hundred times per
    /// picture, most of them only once: those do without.
    other: Option<Decoded>,
    has_changed: bool,
    /// Status.FR, on which the decoded form depends.
    full_fpu: bool,
}

fn filled<T: Copy, const N: usize>(value: T) -> Box<[T; N]> {
    match vec![value; N].into_boxed_slice().try_into() {
        Ok(items) => items,
        Err(_) => unreachable!("the length is N"),
    }
}

impl Decoded {
    fn new() -> Self {
        Self {
            ops: filled(0),
            blocks: filled(0),
            pieces: filled(false),
        }
    }

    fn forget(&mut self, at: usize, length: usize) {
        let pieces = at / PIECE..(at + length).div_ceil(PIECE);
        for piece in pieces {
            if std::mem::take(&mut self.pieces[piece]) {
                let first = piece * PIECE / 4;
                self.ops[first..first + PIECE / 4].fill(0);
                // Blocks that reach into the piece start at most so far before it.
                let start = first.saturating_sub(LONGEST + 2);
                self.blocks[start..first + PIECE / 4].fill(0);
            }
        }
    }
}

impl Code {
    pub fn new() -> Self {
        Self {
            now: Decoded::new(),
            other: None,
            has_changed: false,
            // As in the Status of a CPU that was just switched on.
            full_fpu: true,
        }
    }

    pub fn full_fpu(&self) -> bool {
        self.full_fpu
    }

    pub fn set_full_fpu(&mut self, full: bool, ram: &mut Ram) {
        if full == self.full_fpu {
            return;
        }
        if self.has_changed {
            let other = self.other.get_or_insert_with(Decoded::new);
            std::mem::swap(&mut self.now, other);
        } else {
            self.forget_all(ram);
            self.has_changed = true;
        }
        self.full_fpu = full;
    }

    #[inline(always)]
    pub fn op(&self, at: usize) -> u64 {
        self.now.ops[at]
    }

    /// Length and cost of the block at an index, or 0.
    #[inline(always)]
    pub fn block(&self, at: usize) -> u16 {
        self.now.blocks[at]
    }

    /// Something new is written to a place on a page with the mark for code.
    #[inline(never)]
    pub fn forget(&mut self, at: usize, length: usize) {
        self.now.forget(at, length);
        if let Some(other) = &mut self.other {
            other.forget(at, length);
        }
    }

    pub fn forget_all(&mut self, ram: &mut Ram) {
        for (page, marks) in ram.marks.iter_mut().enumerate() {
            if *marks & mark::CODE != 0 {
                *marks &= !mark::CODE;
                self.forget(page * PAGE, PAGE);
            }
        }
    }

    /// Decodes the block at an index of RAM. 0 if it has to be put together elsewhere,
    /// because its jump has the slot on the next page.
    #[inline(never)]
    pub fn decode_block(&mut self, ram: &mut Ram, at: usize) -> u16 {
        let page_end = (at | (PAGE / 4 - 1)) + 1;
        let word = |index: usize| ram.read32(index as u32 * 4);
        if at + 1 == page_end && is_jump(word(at)) {
            return 0;
        }
        let block = self.decode(at, &|i| word(at + i), page_end - at);
        // The instruction behind the block may be why it ends there.
        let last = (at + usize::from(block & 63)).min(page_end - 1);
        for piece in at * 4 / PIECE..=last * 4 / PIECE {
            self.now.pieces[piece] = true;
        }
        ram.marks[at * 4 / PAGE] |= mark::CODE;
        self.now.blocks[at] = block;
        block
    }

    /// Decodes a block of opcodes from anywhere.
    pub fn decode_elsewhere(&mut self, opcodes: &[u32]) -> u16 {
        self.decode(ELSEWHERE, &|i| opcodes[i], opcodes.len())
    }

    fn decode(&mut self, at: usize, opcode: &dyn Fn(usize) -> u32, room: usize) -> u16 {
        let mut length = 0;
        let mut cost = 0;
        let mut before = 0;
        let mut in_slot = false;
        while length < room {
            let next = opcode(length);
            let jumps = is_jump(next);
            // A jump needs its slot.
            if jumps && !in_slot && length + 1 == room {
                break;
            }
            let mut op = decode(next, self.full_fpu);
            if length + 1 < room && waits(&op, at + length) && opcode(length + 1) == 0 {
                // Like everything else, this must not depend on what was decoded before: an
                // op belongs to all blocks that contain it.
                op.kind = if op.kind == Kind::Jump {
                    Kind::IdleJump
                } else {
                    Kind::Idle
                };
            }
            self.now.ops[at + length] = op.bits();
            cost += cycles(next) + u32::from(waits_for_load(before, next));
            length += 1;
            if in_slot || ends_block(next) {
                break;
            }
            if !jumps && (length >= LONGEST || cost >= COSTLIEST) {
                break;
            }
            in_slot = jumps;
            before = next;
        }
        length as u16 | (cost.min(1023) as u16) << 6
    }
}

/// Whether a jump leads to itself. Of those with a whole address, only the ones in RAM that
/// is not mapped are looked for.
fn waits(op: &Op, at: usize) -> bool {
    match op.kind {
        Kind::BranchEqual => op.a == op.b && op.imm == 0,
        Kind::Jump => op.imm as usize == at * 4,
        _ => false,
    }
}

/// Which lines the caches of the CPU hold, by physical address.
pub struct Caches {
    pub code: [u32; CODE_LINES],
    pub data: [u32; DATA_LINES],
}
nostyra_core_kit::state_fields!(Caches: code, data);
const CODE_LINES: usize = 512;
const DATA_LINES: usize = 512;
const EMPTY: u32 = u32::MAX;
/// Cycles to fill a line of 32 or 16 bytes from RAM.
pub const CODE_MISS: u64 = 48;
pub const DATA_MISS: u64 = 40;

impl Caches {
    pub fn new() -> Self {
        Self {
            code: [EMPTY; CODE_LINES],
            data: [EMPTY; DATA_LINES],
        }
    }

    /// What it costs to fetch the instructions from `at` to `at + bytes`.
    #[inline(always)]
    pub fn fetch(&mut self, at: u32, bytes: u32) -> u64 {
        let mut cost = 0;
        for line in at >> 5..=(at + bytes - 1) >> 5 {
            let tag = &mut self.code[line as usize & (CODE_LINES - 1)];
            if *tag != line {
                *tag = line;
                cost += CODE_MISS;
            }
        }
        cost
    }

    /// Whether data is in the cache; if not, it is from now on.
    #[inline(always)]
    pub fn has(&mut self, at: u32) -> bool {
        let line = at >> 4;
        let tag = &mut self.data[line as usize & (DATA_LINES - 1)];
        let hit = *tag == line;
        if !hit {
            *tag = line;
        }
        hit
    }

    /// The CACHE instruction: which lines are gone afterwards. Memory is always up to date.
    pub fn operate(&mut self, operation: u8, at: u32) {
        let (is_code, kind) = (operation & 3 == 0, operation >> 2);
        let (line, tag) = if is_code {
            let line = at >> 5;
            (line, &mut self.code[line as usize & (CODE_LINES - 1)])
        } else {
            let line = at >> 4;
            (line, &mut self.data[line as usize & (DATA_LINES - 1)])
        };
        match kind {
            // By index: invalidate, load tag (nothing), store tag.
            0 | 2 => *tag = EMPTY,
            1 => {}
            // Create a dirty line without reading it, or fill.
            3 | 5 if !is_code || kind == 5 => {
                if is_code || kind == 3 {
                    *tag = line;
                } else if *tag == line {
                    *tag = EMPTY;
                }
            }
            4 if *tag == line => *tag = EMPTY,
            _ => {}
        }
    }
}

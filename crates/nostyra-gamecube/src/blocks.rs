//! Where a stretch of code ends. The interpreter and translated code look at the time and
//! at interrupts in the same places, so that both give exactly the same run.

use crate::console::Console;
use crate::interp::Op;
use crate::model::place_of;

/// The most instructions in a block.
pub const LONGEST: u32 = 96;
/// The handlers of exceptions lie below.
pub const HANDLERS: u32 = 0x3000;

/// Whether it is of a group in which `ends_block` finds something: quicker to see.
#[inline(always)]
pub fn may_end_block(code: u32) -> bool {
    const GROUPS: u64 = 1 << 3 | 1 << 16 | 1 << 17 | 1 << 18 | 1 << 19 | 1 << 31;
    GROUPS >> (code >> 26) & 1 != 0
}

/// Whether nothing after this instruction belongs to its block.
pub fn ends_block(code: u32) -> bool {
    match code >> 26 {
        // trap, system call, branch
        3 | 17 | 18 => true,
        // An unconditional branch.
        16 => code >> 21 & 0x14 == 0x14,
        19 => match code >> 1 & 0x3FF {
            16 | 528 => code >> 21 & 0x14 == 0x14,
            50 => true,
            _ => false,
        },
        31 => match code >> 1 & 0x3FF {
            // trap, mtmsr, icbi
            4 | 146 | 982 => true,
            // Special registers that change more than themselves.
            467 => !matches!(Op(code).spr(), 1 | 8 | 9 | 26 | 27 | 272..=275 | 912..=919),
            _ => false,
        },
        _ => false,
    }
}

/// Registers that an instruction of a waiting loop reads and writes, as sets of bits; the
/// second word's bits are condition fields. `None` if it does anything else.
fn effects(code: u32) -> Option<([u32; 2], [u32; 2])> {
    let op = Op(code);
    let (d, a, b) = (1 << op.d(), 1 << op.a(), 1 << op.b());
    let a0 = if op.a() == 0 { 0 } else { a };
    let field = 1 << (op.d() >> 2);
    let record = u32::from(op.rc());
    Some(match code >> 26 {
        10 | 11 => ([a, 0], [0, field]),
        14 | 15 => ([a0, 0], [d, 0]),
        16 if code >> 21 & 4 != 0 && code & 1 == 0 => ([0, 1 << (op.a() >> 2)], [0, 0]),
        18 if code & 1 == 0 => ([0, 0], [0, 0]),
        21 => ([d, 0], [a, record]),
        24..=27 => ([d, 0], [a, 0]),
        28 | 29 => ([d, 0], [a, 1]),
        32 | 34 | 40 | 42 => ([a0, 0], [d, 0]),
        31 => match code >> 1 & 0x3FF {
            0 | 32 => ([a | b, 0], [0, field]),
            23 | 87 | 279 | 343 => ([a0 | b, 0], [d, 0]),
            922 | 954 => ([d, 0], [a, record]),
            28 | 60 | 124 | 316 | 444 => ([d | b, 0], [a, record]),
            _ => return None,
        },
        _ => return None,
    })
}

/// Whether the loop from `start` to its branch back at `last` only waits: it writes
/// nothing to memory, and nothing it computes goes on into the next round. Then every
/// round is the same until an event or an interrupt changes memory.
pub fn only_waits(code: impl Iterator<Item = u32>) -> bool {
    let (mut read_first, mut written) = ([0u32; 2], [0u32; 2]);
    for word in code {
        let Some((reads, writes)) = effects(word) else {
            return false;
        };
        for i in 0..2 {
            read_first[i] |= reads[i] & !written[i];
            written[i] |= writes[i];
        }
    }
    read_first[0] & written[0] == 0 && read_first[1] & written[1] == 0
}

/// Addresses that are the same in these bits are so close that they may be in one loop.
pub const NEAR: u32 = 0x3FFF_FF00;
/// The most lines kept of code that cleared itself.
const LINES_KEPT: usize = 64;

impl Console {
    /// The instruction word at an address, if it is in memory.
    pub fn code_at(&self, pc: u32) -> Option<u32> {
        let at = pc & 0x3FFF_FFFF;
        let place = place_of(at);
        let mut b = self.ram.get(place..place + 4)?;
        // Zero is no instruction.
        if b == [0; 4] {
            let mut kept = self.cleared_code.iter();
            if let Some((_, line)) = kept.find(|(line, _)| *line == at & !31) {
                let at = at as usize & 28;
                b = &line[at..at + 4];
            }
        }
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Clears a line of memory. The last thing a disc's start-up program does is to clear
    /// itself; the instruction cache of the console still has it, and so it runs on.
    pub fn clear_line(&mut self, at: u32) {
        if (at ^ self.cpu.pc) & NEAR == 0 {
            let line = at & 0x3FFF_FFE0;
            let place = place_of(line);
            let data = self.ram.get(place..place + 32);
            if let Some(data) = data.filter(|data| data.iter().any(|b| *b != 0)) {
                let data = data.try_into().unwrap_or_default();
                self.cleared_code.retain(|(kept, _)| *kept != line);
                self.cleared_code.truncate(LINES_KEPT - 1);
                self.cleared_code.insert(0, (line, data));
            }
        }
        for i in 0..8 {
            self.write32(at + i * 4, 0);
        }
    }

    /// Whether the block at `start` that ends with a branch at `last` back to `start` is a
    /// loop that only waits.
    pub fn waits(&self, start: u32, last: u32) -> bool {
        last.wrapping_sub(start) < 16 * 4
            && only_waits(
                (start..=last)
                    .step_by(4)
                    .map(|pc| self.code_at(pc).unwrap_or(0)),
            )
    }

    /// After a round of a loop that only waits: whether it waits for main memory. The
    /// hardware has registers that change by themselves, as time passes.
    pub fn waits_for_memory(&self, start: u32) -> bool {
        for pc in (start..).step_by(4).take(16) {
            let op = Op(self.code_at(pc).unwrap_or(0));
            let (kind, base) = (op.0 >> 26, op.a());
            let index = match (kind, op.0 >> 1 & 0x3FF) {
                (32 | 34 | 40 | 42, _) => op.simm(),
                (31, 23 | 87 | 279 | 343) => self.cpu.gpr[op.b()],
                (18, _) => return true,
                (16, _) if pc.wrapping_add((op.0 & 0xFFFC) as i16 as i32 as u32) == start => {
                    return true;
                }
                _ => continue,
            };
            let base = if base == 0 { 0 } else { self.cpu.gpr[base] };
            let at = place_of(self.physical(base.wrapping_add(index)));
            // A load over its own base leaves no address to look at.
            if op.d() == op.a() || at >= self.ram.len() {
                return false;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_that_clears_itself_runs_on() {
        let mut console = Console::new();
        for (i, word) in [
            0x3860_1000u32, // li r3, 0x1000
            0x7C00_1FEC,    // dcbz 0, r3
            0x3880_0007,    // li r4, 7
            0x4800_0000,    // here for ever
        ]
        .iter()
        .enumerate()
        {
            console.write32(0x1000 + i as u32 * 4, *word);
        }
        console.cpu.pc = 0x1000;
        console.run_slice();
        assert_eq!((console.cpu.gpr[4], console.read32(0x1004)), (7, 0));
        console.forget_code(0x8000_1000, 32);
        assert_eq!(console.code_at(0x1004), Some(0));
    }
}

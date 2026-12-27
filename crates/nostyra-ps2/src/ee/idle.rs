//! Loops that wait: programs ask a register or a place in memory again and again until an
//! interrupt or the end of a transfer changes it. Whatever they ask for changes at an event
//! only, so all turns up to the next event are the same and can be taken at once. The time
//! and everything else afterwards is as if they had been run.

use super::op::{branches, Op, LONGEST};
use crate::console::Console;

/// The registers an instruction reads, and those it writes, if it does nothing but
/// calculate or look at something.
fn harmless(code: u32) -> Option<(u32, u32)> {
    let op = Op(code);
    let (s, t, d) = (1 << op.rs(), 1 << op.rt(), 1 << op.rd());
    match op.kind() {
        0 => match op.function() {
            0
            | 2
            | 3
            | 4
            | 6
            | 7
            | 15
            | 20
            | 22
            | 23
            | 32..=39
            | 42..=47
            | 56
            | 58..=60
            | 62
            | 63 => Some((s | t, d)),
            _ => None,
        },
        8..=15 | 24 | 25 | 32..=37 | 39 | 55 => Some((s, t)),
        // cfc2 from the register that tells which unit runs
        18 if op.rs() == 2 && op.rd() == 29 => Some((0, t)),
        _ => None,
    }
}

/// The registers that a branch looks at, if it does nothing else.
fn looks(code: u32) -> Option<u32> {
    let op = Op(code);
    let (s, t) = (1 << op.rs(), 1 << op.rt());
    match op.kind() {
        1 if op.rt() < 4 => Some(s),
        4 | 5 | 20 | 21 => Some(s | t),
        6 | 7 | 22 | 23 => Some(s),
        16..=18 => Some(0),
        _ => None,
    }
}

impl Console {
    /// Whether the block at `start` is a loop in which no turn does anything for the next.
    fn only_looks(&self, start: u32) -> bool {
        let (mut read, mut written) = (0u32, 0u32);
        for i in 0..LONGEST {
            let pc = start.wrapping_add(i * 4);
            let code = self.code_at(pc);
            let Some(registers) = looks(code).filter(|_| branches(code)) else {
                let Some((from, to)) = harmless(code) else {
                    return false;
                };
                read |= from & !written;
                written |= to;
                continue;
            };
            let Some((from, to)) = harmless(self.code_at(pc.wrapping_add(4))) else {
                return false;
            };
            read |= registers & !written;
            read |= from & !written;
            written |= to;
            return Op(code).near(pc) == start && read & written & !1 == 0;
        }
        false
    }

    /// Runs a loop that only looks, from its start on, until it is over or the slice is.
    fn wait_out(&mut self) {
        let start = self.cpu.pc;
        while self.cpu.slice > 0 && self.cpu.pc == start {
            let (before, slice) = (self.cpu.gpr, self.cpu.slice);
            self.holds_until = u64::MAX;
            self.interpret_block();
            if self.cpu.slice <= 0 || self.cpu.pc != start || self.cpu.gpr != before {
                continue;
            }
            // This turn left everything as it was; so will the next ones, as long as the
            // answers stay the same.
            let turn = slice - self.cpu.slice;
            let left = self.cpu.slice;
            let same = self.holds_until.saturating_sub(self.now()) / turn as u64;
            let turns = same.min(left.unsigned_abs().div_ceil(turn.unsigned_abs()).into());
            self.cpu.slice -= turns as i32 * turn;
        }
    }

    /// Whether the block at `start` is a loop that `shorten` can do something about.
    #[cfg(any(
        target_arch = "aarch64",
        target_arch = "x86_64",
        target_arch = "wasm32"
    ))]
    pub fn only_waits(&self, start: u32) -> bool {
        self.only_looks(start) || self.counting(start).is_some()
    }

    /// Takes many turns of a loop that only waits at once. The processor is at its start.
    pub fn shorten(&mut self, start: u32) {
        if self.only_looks(start) {
            self.wait_out();
        } else if let Some(counting) = self.counting(start) {
            self.count_out(&counting);
        }
    }

    /// The interpreter's loop.
    pub fn interpret_slice(&mut self) {
        let mut turns = 0u32;
        while self.cpu.slice > 0 {
            let start = self.cpu.pc;
            self.interpret_block();
            if self.cpu.pc == start {
                turns += 1;
                if turns.is_multiple_of(16) {
                    self.shorten(start);
                }
            } else {
                turns = 0;
            }
        }
    }

    /// The second vector unit's state as an answer to the program.
    pub fn ask_vu1_busy(&mut self) -> bool {
        let busy = self.vu1_busy();
        if busy {
            self.holds_until = self.holds_until.min(self.vu1_free_at);
        }
        busy
    }
}

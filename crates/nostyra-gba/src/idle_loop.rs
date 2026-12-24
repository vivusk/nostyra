//! Skips loops that only wait.
//!
//! A short loop that stores nothing and comes back to its end with all registers as they
//! were a round ago does the same again and again, until an event changes what it reads. So
//! as many rounds as fit before the next event are taken at once. A register that changes
//! with time says how long its value holds: it lowers `Waiting::until`.
//!
//! Equal registers alone prove nothing: the program may have left the loop, stored something
//! and come back. So the round before a skip runs in here, under supervision.

use crate::code::MARK_BITS;
use crate::console::Console;
use crate::cpu::{Cpu, Time};
use crate::decode_arm;

/// Longest loop to look at, in bytes.
const LONGEST: u32 = 64;

pub struct Waiting {
    /// Where the branch is; `NOWHERE` after an event.
    at: u32,
    cpu: Cpu,
    /// The end of the loop in RAM looked at last, and `Code::changes` by then: it was still
    /// harmless.
    harmless: (u32, u32),
    /// Up to when everything read in this round stays as it is.
    pub until: u64,
    /// Every instruction runs on its own.
    #[cfg(test)]
    pub no_shortcuts: bool,
}

pub const NOWHERE: u32 = u32::MAX;

impl Waiting {
    pub fn new() -> Self {
        Self {
            at: NOWHERE,
            cpu: Cpu::default(),
            harmless: (NOWHERE, 0),
            until: u64::MAX,
            #[cfg(test)]
            no_shortcuts: false,
        }
    }

    pub fn forget(&mut self) {
        self.at = NOWHERE;
    }
}

/// Whether the code from `start` to the branch at `end` can be a loop that waits.
pub fn is_waiting_loop(m: &mut Console, start: u32, end: u32) -> bool {
    if start > end || end - start > LONGEST {
        return false;
    }
    if m.cpu.thumb {
        (start..end)
            .step_by(2)
            .all(|address| is_harmless_thumb(m.opcode16(address)))
    } else {
        (start..end)
            .step_by(4)
            .all(|address| decode_arm::is_harmless(m.opcode32(address)))
    }
}

fn is_harmless_thumb(opcode: u16) -> bool {
    match opcode >> 11 {
        0..=7 | 9 | 13 | 15 | 17 | 19..=21 => true,
        // Not BX, and nothing that writes R15.
        8 => opcode & 0x400 == 0 || opcode & 0x300 != 0x300 && opcode & 0x87 != 0x87,
        10 | 11 => opcode >> 9 & 7 >= 3,
        // Conditional branches out of the loop or within it.
        26 | 27 => opcode >> 8 & 15 < 14 && opcode & 0x80 == 0,
        _ => false,
    }
}

impl Console {
    /// The branch at the end of such a loop, taken once more.
    #[inline(never)]
    pub fn go_round(&mut self, start: u32, time: Time) -> Time {
        #[cfg(test)]
        if self.waiting.no_shortcuts {
            return self.jump(start, time);
        }
        let end = self.code.address(self.at - 1);
        if !self.stands_still() || !self.is_still_harmless(start, end) {
            self.waiting.at = self.at;
            self.remember();
            return self.jump(start, time);
        }
        let before = time;
        self.waiting.until = u64::MAX;
        let mut time = self.jump(start, time);
        // As in `run_cpu`, but only as long as the program stays in the loop.
        while time.clock < self.next_event {
            let address = self.pc();
            if !(start..=end).contains(&address) {
                break;
            }
            time.clock = (time.clock + self.fetch.base).max(time.ready);
            time.ready += self.fetch.step;
            if self.code.is_behind_page(self.at) {
                time = self.turn_page(time);
            }
            self.at += 1;
            if address == end && self.stands_still() {
                return self.jump(start, self.skip_rounds(before, time));
            }
            time = self.run_op(self.code.ops[self.at as usize - 1], time);
            if address == end {
                break;
            }
        }
        time
    }

    fn remember(&mut self) {
        let (old, new) = (&mut self.waiting.cpu, &self.cpu);
        old.r = new.r;
        (old.n, old.z, old.c, old.v) = (new.n, new.z, new.c, new.v);
    }

    /// Whether everything is as it was at the end of the last round.
    fn stands_still(&self) -> bool {
        let (old, new) = (&self.waiting.cpu, &self.cpu);
        self.waiting.at == self.at
            && old.r[..15] == new.r[..15]
            && [old.n, old.z, old.c, old.v] == [new.n, new.z, new.c, new.v]
    }

    /// Code in RAM may have changed since the branch was decoded.
    fn is_still_harmless(&mut self, start: u32, end: u32) -> bool {
        let now = (end, self.code.changes);
        if self.ram_offset(end).is_none() || self.waiting.harmless == now {
            return true;
        }
        let is_harmless = is_waiting_loop(self, start, end);
        if is_harmless {
            self.waiting.harmless = now;
            // Parts that never ran are not marked yet.
            for address in (start..end).step_by(1 << MARK_BITS).chain([end]) {
                if let Some(at) = self.ram_offset(address) {
                    self.code.marks[at >> MARK_BITS] = true;
                }
            }
        }
        is_harmless
    }

    /// A round took from `before` to `time`: adds as many as fit before something changes.
    fn skip_rounds(&self, before: Time, mut time: Time) -> Time {
        let period = time.clock - before.clock;
        let end = self.next_event.min(self.waiting.until);
        if time.ready.wrapping_sub(before.ready) == period && end > time.clock {
            let skipped = (end - 1 - time.clock) / period * period;
            time.clock += skipped;
            time.ready += skipped;
        }
        time
    }
}

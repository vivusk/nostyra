//! Skips loops that only wait.
//!
//! A short loop that stores nothing and comes back to its end with all registers as they
//! were a round ago does the same again and again, until an event changes what it reads. So
//! as many rounds as fit before the next event are taken at once. A register that changes
//! with time (`Console::changes_at`) says how long its value holds.

use crate::console::Console;
use crate::cpu::{Cpu, Time};
use crate::decode_arm;

/// Longest loop to look at, in bytes.
const LONGEST: u32 = 64;

pub struct Waiting {
    /// Where the branch is; `NOWHERE` after an event.
    at: u32,
    cpu: Cpu,
    time: Time,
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
            time: Time::default(),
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
    /// At the end of such a loop, about to go round again.
    pub fn skip_waiting(&mut self, mut time: Time) -> Time {
        #[cfg(test)]
        if self.waiting.no_shortcuts {
            return time;
        }
        let waiting = &mut self.waiting;
        let same = waiting.at == self.at
            && waiting.cpu.r[..15] == self.cpu.r[..15]
            && [waiting.cpu.n, waiting.cpu.z, waiting.cpu.c, waiting.cpu.v]
                == [self.cpu.n, self.cpu.z, self.cpu.c, self.cpu.v];
        let period = time.clock.wrapping_sub(waiting.time.clock);
        if same && period > 0 && time.ready.wrapping_sub(waiting.time.ready) == period {
            let end = self.next_event.min(waiting.until);
            if end > time.clock {
                let skipped = (end - 1 - time.clock) / period * period;
                time.clock += skipped;
                time.ready += skipped;
            }
        } else {
            waiting.at = self.at;
            waiting.cpu.r = self.cpu.r;
            waiting.cpu.n = self.cpu.n;
            waiting.cpu.z = self.cpu.z;
            waiting.cpu.c = self.cpu.c;
            waiting.cpu.v = self.cpu.v;
        }
        waiting.time = time;
        waiting.until = u64::MAX;
        time
    }
}

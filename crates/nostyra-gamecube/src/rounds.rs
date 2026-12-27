//! Long loops that only wait, through as many functions as they like. When a whole round
//! leaves every register and all of memory as they were, and asks nothing of the hardware,
//! all rounds after it do the same. They are skipped by whole rounds, so the run stays
//! exactly the one it would have been.

use std::collections::HashSet;

use crate::console::Console;
use crate::cpu::Cpu;
use crate::model::address_of;

/// The longest round that is looked for, in cycles.
const LONGEST_ROUND: i32 = 12_000;
/// Cycles after which the state to compare with is taken anew for the first time.
const FIRST_LOOK: i32 = 1000;
/// Slices to let pass at most after a look for nothing: anywhere, and in code that has
/// waited before. The two are counted apart, so that a game that waits after much work is
/// seen at once.
const PAUSES: [u32; 2] = [256, 8];

#[derive(Default)]
pub struct Rounds {
    /// A round is being watched.
    pub watching: bool,
    /// It read what changes by itself, or did more than change memory.
    pub reached_out: bool,
    /// Words of memory from before its writes, by address.
    before: Vec<(u32, u32)>,
    /// Cycles of a round. 0 when none is known.
    length: i32,
    /// Where blocks of such loops began, and the longest round of them.
    known: HashSet<u32>,
    longest: i32,
    pause: [u32; 2],
    last_pause: [u32; 2],
    pub off: bool,
}

impl Rounds {
    /// Another state was loaded.
    pub fn forget(&mut self) {
        *self = Self {
            off: self.off,
            ..Self::default()
        };
    }

    /// Something happened that the loop may wait for.
    pub fn end(&mut self) {
        if self.length != 0 {
            self.length = 0;
            self.pause = [0; 2];
            self.last_pause = [0; 2];
        }
    }
}

/// Whether two states of the processor are the same but for the time.
fn same(a: &Cpu, b: &Cpu) -> bool {
    let bits = |cpu: &Cpu| cpu.ps.map(|pair| pair.map(f64::to_bits));
    a.gpr == b.gpr
        && (a.cr, a.ca, a.so, a.ov, a.string_bytes) == (b.cr, b.ca, b.so, b.ov, b.string_bytes)
        && (a.pc, a.lr, a.ctr, a.msr, a.fpscr) == (b.pc, b.lr, b.ctr, b.msr, b.fpscr)
        && (a.srr0, a.srr1, a.dar, a.dsisr) == (b.srr0, b.srr1, b.dar, b.dsisr)
        && (a.gqr, a.sr, a.reserved) == (b.gqr, b.sr, b.reserved)
        && (a.pipe, a.pipe_bytes) == (b.pipe, b.pipe_bytes)
        && bits(a) == bits(b)
        && a.spr == b.spr
}

impl Console {
    /// Notes a word before it is written.
    pub fn keep_word(&mut self, at: usize, bytes: usize) {
        for at in (at & !3..at + bytes).step_by(4) {
            let at = address_of(at);
            if let Some(word) = self.code_at(at) {
                self.rounds.before.push((at, word));
            }
        }
    }

    /// At the start of a slice: passes the rounds of a waiting loop that fit into it.
    pub fn skip_rounds(&mut self) {
        // An interrupt that waits comes as soon as the loop lets it.
        if self.rounds.off || self.interrupts() != 0 || self.hw.decrementer_due {
            return;
        }
        if self.rounds.length == 0 {
            let been_here = self.rounds.known.contains(&self.cpu.pc);
            let pause = &mut self.rounds.pause[usize::from(been_here)];
            if *pause > 0 {
                *pause -= 1;
                return;
            }
            self.look_for_rounds(been_here);
        }
        let length = self.rounds.length;
        if length != 0 && self.cpu.slice > length {
            let passed = (self.cpu.slice - 1) / length * length;
            self.cpu.slice -= passed;
            self.counts.idle_cycles += passed as u64;
        }
    }

    fn look_for_rounds(&mut self, been_here: bool) {
        let limit = if been_here {
            FIRST_LOOK + 2 * self.rounds.longest
        } else {
            2 * LONGEST_ROUND
        };
        let mut blocks = Vec::new();
        self.rounds.watching = true;
        self.rounds.reached_out = false;
        let length = self.watch(&mut blocks, limit);
        self.rounds.watching = false;
        self.rounds.before.clear();
        if let Some(length) = length {
            self.rounds.length = length;
            // A few loops are plenty; more would be a mistake that grows.
            if self.rounds.known.len() > 10_000 {
                self.rounds.known.clear();
                self.rounds.longest = 0;
            }
            self.rounds.longest = self.rounds.longest.max(length);
            self.rounds.known.extend(blocks);
        } else {
            let i = usize::from(been_here);
            let pause = (self.rounds.last_pause[i] * 2).clamp(1, PAUSES[i]);
            self.rounds.last_pause[i] = pause;
            self.rounds.pause[i] = pause;
        }
    }

    /// Goes on by interpreting until the state from a moment ago comes back; gives the
    /// cycles between.
    fn watch(&mut self, blocks: &mut Vec<u32>, limit: i32) -> Option<i32> {
        let start = self.cpu.slice;
        let mut old = self.cpu.clone();
        let mut next_look = FIRST_LOOK;
        while self.interpret_block() {
            let gone = start - self.cpu.slice;
            if self.rounds.reached_out || self.cpu.slice <= 0 || gone > limit {
                return None;
            }
            blocks.push(self.cpu.pc);
            if self.cpu.pc == old.pc && same(&self.cpu, &old) && self.memory_came_back() {
                return Some(old.slice - self.cpu.slice);
            }
            // The first round may still differ: later ones start from a later moment.
            if gone > next_look {
                next_look *= 2;
                old = self.cpu.clone();
                self.rounds.before.clear();
                blocks.clear();
            }
        }
        None
    }

    fn memory_came_back(&mut self) -> bool {
        let mut before = std::mem::take(&mut self.rounds.before);
        // The first note of a word is the oldest; sorting keeps their order.
        before.sort_by_key(|&(at, _)| at);
        before.dedup_by_key(|&mut (at, _)| at);
        let same = before
            .iter()
            .all(|&(at, word)| self.code_at(at) == Some(word));
        self.rounds.before = before;
        same
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes 0 and 1 to a word in turn until another word changes.
    const LOOP: [u32; 8] = [
        0x3860_0000, // li r3, 0
        0x9060_2000, // stw r3, 0x2000(0)
        0x3860_0001, // li r3, 1
        0x9060_2000, // stw r3, 0x2000(0)
        0x8080_3000, // lwz r4, 0x3000(0)
        0x2C04_0000, // cmpwi r4, 0
        0x4182_FFE8, // beq to the start
        0x4800_0000, // stay here
    ];

    fn console(code: &[u32], off: bool) -> Console {
        let mut console = Console::new();
        for (i, word) in code.iter().enumerate() {
            console.ram[0x1000 + i * 4..][..4].copy_from_slice(&word.to_be_bytes());
        }
        console.cpu.pc = 0x1000;
        console.rounds.off = off;
        console
    }

    #[test]
    fn skipped_rounds_change_nothing_but_the_work() {
        let (mut all, mut skipping) = (console(&LOOP, true), console(&LOOP, false));
        for slice in 0..40 {
            if slice == 30 {
                for console in [&mut all, &mut skipping] {
                    if let Some(word) = console.ram_block(0x3000, 4) {
                        word.fill(1);
                    }
                }
            }
            all.run_slice();
            skipping.run_slice();
            assert!(same(&all.cpu, &skipping.cpu), "slice {slice}");
            assert_eq!(all.now(), skipping.now());
            assert_eq!(all.cpu.pc == 0x101C, slice >= 30);
        }
        assert!(all.ram == skipping.ram);
        assert!(skipping.counts.instructions * 5 < all.counts.instructions);
    }

    #[test]
    fn a_loop_that_counts_is_no_waiting_loop() {
        let mut code = LOOP;
        code[2] = 0x38A5_0001; // addi r5, r5, 1
        let mut console = console(&code, false);
        for _ in 0..40 {
            console.run_slice();
        }
        assert!(console.rounds.known.is_empty());
        assert_eq!(console.counts.idle_cycles, 0);
    }

    #[test]
    fn a_loop_that_asks_the_hardware_is_left_alone() {
        let mut code = LOOP;
        code[0] = 0x3CC0_CC00; // lis r6, 0xCC00
        code[2] = 0xA0E6_202C; // lhz r7, 0x202C(r6): the beam's line
        let mut console = console(&code, false);
        console.cpu.msr = crate::cpu::msr::DR;
        for _ in 0..40 {
            console.run_slice();
        }
        assert!(console.rounds.known.is_empty());
    }
}

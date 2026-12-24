//! Fast-forwards loops that only wait for an interrupt.
//!
//! A loop that comes back to the same address with the same registers, wrote nothing and
//! read nothing that changes by itself will repeat exactly until the next event. Whole
//! iterations are then skipped, so the result is identical to running them.

use crate::cpu_registers::CpuRegisters;
use crate::processor::{Bus, Processor};

#[derive(Default)]
pub struct IdleLoop {
    /// Registers when the loop head was last reached.
    snapshot: CpuRegisters,
    clock: i32,
    /// Something happened since the snapshot that may end the loop.
    pub dirty: bool,
    /// Clock at which a value read since the snapshot changes on its own.
    pub limit: Option<i32>,
    /// The loop read a status register the owner knows how to wait for.
    pub polled: bool,
}

impl IdleLoop {
    /// Time passed, or its origin moved, without the loop noticing: keep the measured
    /// period right.
    #[inline(always)]
    pub fn shift_clock(&mut self, clocks: i32) {
        self.clock += clocks;
        // Blanking flags were read against the old position.
        self.dirty |= self.limit.is_some();
    }
}

/// Longest loop worth following across events; far shorter than the gap between two events.
const LONGEST_WAIT: i32 = 150;

/// Clocks of each instruction of a waiting loop.
#[derive(Default)]
pub struct LoopSteps {
    clocks: [i32; 3],
    count: usize,
}

impl LoopSteps {
    /// `clocks` holds at most three instructions.
    pub fn new(clocks: &[i32]) -> Self {
        let mut steps = Self::default();
        for (step, &clocks) in steps.clocks.iter_mut().zip(clocks) {
            *step = clocks;
            steps.count += 1;
        }
        steps
    }

    pub fn iter(&self) -> impl Iterator<Item = i32> + '_ {
        self.clocks[..self.count].iter().copied()
    }

    pub fn period(&self) -> i32 {
        self.iter().sum()
    }
}

impl<B: Bus> Processor<B> {
    /// Called when a backward jump lands on `cpu.pc`.
    #[inline(always)]
    pub(crate) fn skip_idle_loop(&mut self) {
        if self.idle.polled {
            self.idle.polled = false;
            B::skip_polling(self);
        }
        if !self.idle.dirty && self.idle.snapshot == self.cpu {
            self.skip_iterations();
        }
        // Copying the registers on every loop is only worth it for short waits, but
        // telling those apart costs as much as the copy.
        self.idle.snapshot = self.cpu.clone();
        self.idle.clock = self.clock;
        self.idle.dirty = false;
        self.idle.limit = None;
    }

    #[cold]
    fn skip_iterations(&mut self) {
        let period = self.clock - self.idle.clock;
        if period <= 0 {
            return;
        }
        if period <= LONGEST_WAIT && self.idle.limit.is_none() {
            if let Some(steps) = self.loop_steps(period) {
                B::wait_across_events(self, &steps);
                if self.idle.dirty {
                    return;
                }
            }
        }
        let limit = self
            .idle
            .limit
            .map_or(self.next_event, |at| at.min(self.next_event));
        let left = limit.saturating_sub(self.clock);
        if left > 0 {
            self.clock += left / period * period;
        }
    }

    /// Splits the loop at `pc` into its instructions if it is one of the usual waits: a
    /// load or test, perhaps a comparison with a constant, and a short branch back.
    fn loop_steps(&mut self, period: i32) -> Option<LoopSteps> {
        let start = self.cpu.pb | u32::from(self.cpu.pc);
        if start & 0xFFF > 0xFF0 {
            return None;
        }
        let code: [u8; 8] = std::array::from_fn(|i| self.map.peek(start + i as u32));
        let byte = self.bus_clocks(start);
        let (width, mut at) = (if self.cpu.m8 { 1 } else { 2 }, 0);
        let mut constant = 0;
        if code[0] != 0x80 {
            at = match code[0] {
                0xA5 | 0x24 | 0xC5 => 2, // LDA, BIT, CMP direct page
                0xAD | 0x2C | 0xCD => 3, // the same, absolute
                0xAF => 4,               // LDA long
                _ => return None,
            };
            if matches!(code[at], 0x29 | 0xC9) {
                constant = (1 + width as i32) * byte;
                at += 1 + width;
            }
        }
        let closes = matches!(
            code.get(at)?,
            0x10 | 0x30 | 0x50 | 0x70 | 0x80 | 0x90 | 0xB0 | 0xD0 | 0xF0
        ) && *code.get(at + 1)? as i8 as isize == -(at as isize + 2);
        if !closes {
            return None;
        }
        let branch = 2 * byte + B::INTERNAL;
        let first = period - branch - constant;
        let steps = match (at, constant) {
            (0, _) => LoopSteps::new(&[branch]),
            (_, 0) => LoopSteps::new(&[first, branch]),
            _ => LoopSteps::new(&[first, constant, branch]),
        };
        (steps.period() == period && steps.iter().all(|clocks| clocks > 0)).then_some(steps)
    }
}

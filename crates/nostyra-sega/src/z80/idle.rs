//! Loops that only wait.
//!
//! If the registers are the same as when the loop was entered the last time, nothing was
//! written and nothing read can have changed, then the next pass will do the same again.
//! Whole passes are skipped up to the moment something can change, so the result is that of
//! running them.

use super::alu::SZP;
use super::{Z80Bus, A, F, Z80};

/// Longer jumps back are no waiting loops.
const LONGEST: u16 = 64;

/// Everything a pass may change but the refresh counter, packed for a quick comparison.
type Snapshot = ([u64; 2], [u16; 4], [u8; 2]);

#[derive(Clone, Default)]
pub(super) struct IdleLoop {
    /// Where the loop starts; `None` if none is watched.
    start: Option<u16>,
    registers: Snapshot,
    clock: i32,
    refresh: u8,
}

impl IdleLoop {
    #[inline]
    pub(super) fn forget(&mut self) {
        self.start = None;
    }
}

impl Z80 {
    fn snapshot(&self) -> Snapshot {
        (
            [self.r, self.shadow].map(u64::from_le_bytes),
            [self.sp, self.index[0], self.index[1], self.wz],
            [self.i, self.iff1.into()],
        )
    }

    /// Whether the next instructions may be done at once: not if the run ends or an interrupt
    /// comes before them.
    #[inline]
    fn may_skip<BUS: Z80Bus>(&self, bus: &BUS) -> bool {
        crate::skipping() && !(bus.attention() && (bus.stop() || self.iff1 && bus.irq()))
    }

    /// A jump back to `self.pc` from `from`.
    #[inline]
    pub(super) fn jumped<BUS: Z80Bus>(&mut self, bus: &mut BUS, from: u16) {
        if from.wrapping_sub(self.pc) <= LONGEST {
            self.pass_done(bus);
        }
    }

    fn pass_done<BUS: Z80Bus>(&mut self, bus: &mut BUS) {
        let registers = self.snapshot();
        if self.idle.start == Some(self.pc)
            && self.idle.registers == registers
            && self.may_skip(bus)
        {
            if let Some(limit) = bus.stable_until() {
                let length = self.clock - self.idle.clock;
                let left = self.until.min(limit) - self.clock;
                // One pass less than would fit: the reads of the last one must be in time.
                let passes = left / length.max(1) - 1;
                if passes > 0 {
                    self.clock += passes * length;
                    let refreshes = self.refresh.wrapping_sub(self.idle.refresh);
                    self.refresh = self
                        .refresh
                        .wrapping_add(refreshes.wrapping_mul(passes as u8));
                }
            }
        }
        self.idle = IdleLoop {
            start: Some(self.pc),
            registers,
            clock: self.clock,
            refresh: self.refresh,
        };
        bus.start_watch();
    }

    /// A jump back to `self.pc` over `body` bytes that may be a delay: DEC r, or
    /// DEC rr / LD A,half / OR other half. Does as many passes as there is time for, but not
    /// the last one.
    pub(super) fn count_down<BUS: Z80Bus>(&mut self, bus: &mut BUS, body: u16, jump: i32) {
        let start = self.pc;
        let code = [0, 1, 2].map(|at| bus.peek(start.wrapping_add(at)).unwrap_or(0));
        let left = self.until - self.clock;
        // JR NZ or JP NZ, not another condition.
        let not_zero = matches!(bus.peek(start.wrapping_add(body)), Some(0x20 | 0xC2));
        let number = usize::from(code[0] >> 3 & 7);
        if !not_zero || !self.may_skip(bus) {
            // Nothing to skip.
        } else if body == 1 && code[0] & 0xC7 == 0x05 && number != F {
            let more = i32::from(self.r[number].wrapping_sub(1));
            let passes = (left / (4 + jump)).clamp(0, more);
            if passes > 0 {
                self.r[number] = self.decrement((more - passes + 2) as u8);
                self.clock += passes * (4 + jump);
                self.refresh = self.refresh.wrapping_add((2 * passes) as u8);
            }
            return;
        } else if body == 3 && matches!(code[0], 0x0B | 0x1B | 0x2B) {
            let high = code[0] >> 4 << 1;
            let halves = [code[1].wrapping_sub(0x78), code[2].wrapping_sub(0xB0)];
            if halves == [high, high + 1] || halves == [high + 1, high] {
                let more = i32::from(self.pair(high.into()).wrapping_sub(1));
                let passes = (left / (14 + jump)).clamp(0, more);
                if passes > 0 {
                    let [a, b] = ((more - passes + 1) as u16).to_be_bytes();
                    self.set_pair(high.into(), u16::from_be_bytes([a, b]));
                    self.r[A] = a | b;
                    self.r[F] = SZP[usize::from(a | b)];
                    self.clock += passes * (14 + jump);
                    self.refresh = self.refresh.wrapping_add((4 * passes) as u8);
                }
                return;
            }
        }
        self.jumped(bus, start.wrapping_add(body + 2));
    }

    /// `DJNZ $` is a delay: passes of 13 cycles, of which the last takes 8. Does as many as
    /// there is time for and returns what is left in B after one more.
    #[inline]
    pub(super) fn delay<BUS: Z80Bus>(&mut self, bus: &BUS, count: u8) -> u8 {
        let more = i32::from(count.wrapping_sub(1));
        let start = self.pc.wrapping_sub(2);
        // Not where fetching takes extra time.
        if !self.may_skip(bus) || bus.peek(start).is_none() {
            return more as u8;
        }
        let passes = ((self.until - self.clock) / 13).clamp(0, more);
        if passes > 0 {
            self.clock += passes * 13;
            self.refresh = self.refresh.wrapping_add(passes as u8);
            self.wz = start;
        }
        (more - passes) as u8
    }
}

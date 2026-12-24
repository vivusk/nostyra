//! What it costs the CPU when the sound or the sprites fetch bytes themselves.
//!
//! DMA reads in every other cycle ("get") and writes in the ones between ("put"). The
//! sound stops the CPU, waits a cycle, waits for a get cycle and reads. The CPU only stops
//! in cycles in which it reads.

use crate::cartridge::Region;
use crate::console::{Bus, NEVER};

/// The opcode whose bus cycles are also those of an interrupt.
pub const BREAK: u8 = 0x00;

/// The longest instruction takes 8 cycles.
const LONGEST: i32 = 8;

/// The last cycles of an instruction in which it writes, counted from its end: first and
/// last of them.
fn writes(opcode: u8) -> Option<(i32, i32)> {
    match opcode {
        BREAK => Some((4, 2)),
        // JSR, PHP and PHA.
        0x20 => Some((2, 1)),
        0x08 | 0x48 => Some((0, 0)),
        // Stores, then the ones that change memory.
        0x81 | 0x83..=0x87 | 0x8C..=0x8F | 0x91 | 0x93..=0x97 | 0x99 | 0x9B..=0x9F => Some((0, 0)),
        0x80..=0xBF => None,
        _ => match opcode & 0x1F {
            0x03 | 0x06 | 0x07 | 0x0E | 0x0F | 0x13 | 0x16 | 0x17 | 0x1B | 0x1E | 0x1F => {
                Some((1, 0))
            }
            _ => None,
        },
    }
}

impl Bus {
    #[inline(always)]
    fn is_get(&self, clock: i32) -> bool {
        (clock + self.parity) & 1 != 0
    }

    /// Before the CPU goes on at `pc`: when it has to be stopped to be asked for its
    /// instruction, for the next byte of sound.
    #[inline(always)]
    pub(crate) fn sound_dma_event(&self) -> i32 {
        let halt = self.apu.next_halt();
        if halt == NEVER {
            return NEVER;
        }
        (halt - LONGEST - 1).max(self.clock + 1)
    }

    /// Whether the event before `clock` was only planned for the next byte of sound.
    pub(crate) fn only_sound_is_due(&mut self, clock: i32) -> bool {
        self.clock = clock;
        if self.sound_dma_event() > clock + 1 {
            return false;
        }
        self.sync_events(clock);
        self.nmi_at >= clock && !self.irq()
    }

    /// Remembers the instruction at `pc` if the sound may stop the CPU in it.
    #[inline(always)]
    pub(crate) fn watch_instruction(&mut self, pc: u16) {
        if self.apu.next_halt() <= self.clock + LONGEST {
            self.running = self.map.code(pc) as u8;
        }
    }

    /// Adds what the sound's fetches cost during `opcode`, which ends at `self.clock`.
    /// Returns how much of that comes after the CPU looked for interrupts.
    #[inline(always)]
    pub(crate) fn pay_for_sound(&mut self, opcode: u8) -> i32 {
        let mut late = 0;
        while self.apu.next_halt() <= self.clock {
            late = self.pay_for_byte(opcode);
        }
        late
    }

    #[cold]
    fn pay_for_byte(&mut self, opcode: u8) -> i32 {
        let end = self.clock;
        let mut halt = self.take_halt();
        if let Some((first, last)) = writes(opcode) {
            if (last..=first).contains(&(end - halt)) {
                halt = end - last + 1;
            }
        }
        let cost = self.cost(halt);
        self.clock += cost;
        self.idle.dirty = true;
        if halt >= end {
            cost
        } else {
            0
        }
    }

    /// The cycles a fetch takes that stops the CPU at `halt`.
    #[inline(always)]
    fn cost(&self, halt: i32) -> i32 {
        if self.is_get(halt) {
            3
        } else {
            4
        }
    }

    /// The clock at which the next byte's DMA tries to stop the CPU, which is over.
    fn take_halt(&mut self) -> i32 {
        let halt = self.apu.next_halt();
        self.sync_apu(halt);
        self.apu.halts = [self.apu.halts[1], NEVER];
        halt
    }

    /// When a read at `clock` really happens if a fetch stops the CPU before or in it.
    #[inline(always)]
    pub(crate) fn after_sound(&self, clock: i32) -> i32 {
        let halt = self.apu.next_halt();
        if halt > clock {
            clock
        } else {
            clock + self.cost(halt)
        }
    }

    /// Whether a fetch stops the CPU in this very read. The CPU then repeats it, and the
    /// controllers send their next bit. PAL consoles stop elsewhere.
    pub(crate) fn sound_repeats_read(&self, clock: i32) -> bool {
        self.region == Region::Ntsc && self.apu.next_halt() == clock
    }

    /// The end of sprite DMA that the write at `clock` begins.
    pub(crate) fn sprite_dma_end(&mut self, mut clock: i32) -> i32 {
        // Before the write.
        while self.apu.next_halt() < clock {
            let halt = self.take_halt();
            clock += self.cost(halt);
        }
        // It stops the CPU in the next cycle and begins in the next get cycle after that.
        let begin = clock + if self.is_get(clock) { 2 } else { 3 };
        let mut end = begin + 511;
        while self.apu.next_halt() <= end {
            // Both can wait at the same time, but the sound reads first.
            let ready = self.take_halt().max(clock + 1) + 2;
            let get = ready + i32::from(!self.is_get(ready));
            if get > end {
                end = get;
            } else {
                end += 2;
            }
        }
        end
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fuzz_tests::{console, rom};

    #[test]
    fn sprites_wait_for_the_sound() {
        let mut console = console(&rom(0, 0, true));
        let bus = &mut console.bus;
        for (begin, alone) in [(1001, 513), (1000, 514)] {
            let begin = begin + (bus.parity & 1);
            let mut cycles = |halt| {
                bus.apu.halts = [halt, NEVER];
                bus.sprite_dma_end(begin) - begin
            };
            assert_eq!(cycles(NEVER), alone);
            let last = begin + alone;
            for (halt, more) in [(last - 200, 2), (last - 4, 2), (last - 2, 1), (last, 3)] {
                assert_eq!(cycles(halt), alone + more, "{halt} of {begin}..{last}");
            }
        }
    }

    #[test]
    fn knows_when_instructions_write() {
        assert_eq!(writes(0x8D), Some((0, 0)));
        assert_eq!(writes(0xEE), Some((1, 0)));
        assert_eq!(writes(0x20), Some((2, 1)));
        for reads in [0xAD, 0x8A, 0x9A, 0xBE, 0x4C, 0x60, 0x0A, 0xEB, 0x0B] {
            assert_eq!(writes(reads), None, "{reads:x}");
        }
    }
}

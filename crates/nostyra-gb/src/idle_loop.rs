//! Fast-forwards loops that only wait.
//!
//! A loop that comes back to the same address with the same registers, wrote nothing and
//! read nothing that changes by itself will repeat exactly until the next event. Whole
//! iterations are then skipped, so the result is identical to running them.

use crate::bus::Bus;
use crate::cpu_registers::{Flags, Registers};
use crate::ppu_timing::NEVER;

pub struct WaitLoop {
    /// Registers and time when a loop was last closed.
    registers: Registers,
    clock: u64,
    /// Something was written since.
    pub disturbed: bool,
}

impl WaitLoop {
    pub fn new() -> Self {
        Self {
            registers: Registers::default(),
            clock: 0,
            disturbed: true,
        }
    }

    /// The program jumped back. Returns the time, which is later if iterations were skipped.
    #[inline]
    pub fn closed(&mut self, registers: Registers, clock: u64, end: u64) -> u64 {
        let mut clock = clock;
        if !self.disturbed && self.registers == registers {
            let period = clock - self.clock;
            if period > 0 && end > clock {
                clock += (end - clock) / period * period;
            }
        }
        self.registers = registers;
        self.clock = clock;
        self.disturbed = false;
        clock
    }
}

impl Bus {
    /// The program jumped back: skips repetitions of a loop that only waits.
    #[inline(never)]
    pub fn close_loop(&mut self, registers: Registers, clock: u64) -> u64 {
        let end = self.next_event.min(self.steady_until);
        self.steady_until = NEVER;
        self.wait.closed(registers, clock, end)
    }
}

/// A jump back over one or three bytes may close a delay loop: `dec r; jr nz`, or
/// `dec rr; ld a, high; or low; jr nz`. Leaves only the last rounds to be run.
#[inline(never)]
pub fn count_down(r: &mut Registers, target: u16, clock: u64, bus: &mut Bus) -> u64 {
    let room = bus.next_event.saturating_sub(clock);
    let code: [u8; 5] = std::array::from_fn(|i| {
        let address = target.wrapping_add(i as u16);
        let at = bus.read_map[usize::from(address >> 12)].wrapping_add(address.into());
        match (bus.mem.get(at as usize), address) {
            (Some(&byte), _) => byte,
            // Waiting for the sprite copy happens here.
            (None, 0xFF80..=0xFFFE) => bus.hram[usize::from(address & 0x7F)],
            _ => 0,
        }
    });
    match code {
        // DEC r; JR NZ.
        [opcode, 0x20, 0xFD, ..] if opcode & 0xC7 == 0x05 && opcode != 0x35 => {
            let left = u64::from(r.get(opcode >> 3));
            let round = 4 * bus.cycle;
            let skipped = (room / round).min(left.wrapping_sub(1) & 0xFF);
            if skipped > 0 {
                let last = left.wrapping_sub(skipped) as u8;
                r.set(opcode >> 3, last);
                r.flags = r.flags.decrement(last.wrapping_add(1));
            }
            clock + skipped * round
        }
        // DEC rr; LD A, high; OR low; JR NZ, or the halves the other way round.
        [opcode, load, or, 0x20, 0xFB] if opcode & 0xCF == 0x0B && opcode < 0x30 => {
            let high = opcode >> 3 & 6;
            let halves = [(0x78 | high, 0xB1 | high), (0x79 | high, 0xB0 | high)];
            if !halves.contains(&(load, or)) {
                return clock;
            }
            let left = u16::from_be_bytes([r.get(high), r.get(high | 1)]);
            let round = 7 * bus.cycle;
            let skipped = (room / round).min(u64::from(left.wrapping_sub(1)));
            if skipped > 0 {
                let [upper, lower] = left.wrapping_sub(skipped as u16).to_be_bytes();
                r.set(high, upper);
                r.set(high | 1, lower);
                r.a = upper | lower;
                r.flags = Flags::logic(r.a, 0);
            }
            clock + skipped * round
        }
        _ => clock,
    }
}

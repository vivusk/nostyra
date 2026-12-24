//! Loops in which the main CPU waits: for an interrupt, for blanking, for the SuperFX.
//!
//! Games spend much of a frame in them. Scanline events that cannot interrupt the CPU go
//! by here without returning to the instruction loop, at the same clocks as if it had run.

use crate::chips::{Chip, SHARED_LAG};
use crate::console::{Console, LineEvent};
use crate::idle_loop::LoopSteps;

/// Timer IRQs from here on cannot hit an instruction that runs across the DRAM refresh.
const LATE_IRQ: i32 = 900;
/// Status register of the SuperFX.
const GSU_STATUS: [u8; 2] = [0x30, 0x30];
/// Its bit that says the chip is running.
const GO: u8 = 0x20;
const BLANKING_STATUS: [u8; 2] = [0x12, 0x42];

impl Console {
    /// Lets events pass while the CPU loops at `pc`; `steps` are the loop's instructions,
    /// its only read being in the first one.
    #[inline(never)]
    pub(crate) fn pass_events(&mut self, steps: &LoopSteps) {
        let period = steps.period();
        (self.idle.dirty, self.idle.limit) = (false, None);
        while self.next_event > self.clock && self.next_event_is_harmless() {
            self.clock += (self.next_event - self.clock) / period * period;
            if self.clock >= self.next_event {
                self.pass_event();
            } else {
                for clocks in steps.iter() {
                    self.clock += clocks;
                    if self.clock >= self.next_event {
                        self.pass_event();
                    }
                }
            }
            if self.idle.dirty {
                break;
            }
        }
    }

    fn pass_event(&mut self) {
        self.run_events();
        self.plan_next_event();
    }

    /// Whether the CPU goes on undisturbed after the next event, and after the one behind
    /// it if a long HDMA makes the two fall together.
    fn next_event_is_harmless(&self) -> bool {
        let (io, line) = (&self.bus.io, self.bus.line);
        // A finished picture is handed over at the next event, whatever that is.
        if self.bus.frame_done || io.nmi_pending || !self.bus.chip.stays_quiet() {
            return false;
        }
        let irq = io.irq_position(line);
        if self.bus.line_event == LineEvent::Refresh {
            return irq.is_none_or(|at| at >= LATE_IRQ);
        }
        let next_line = (line + 1) % self.bus.lines_per_frame;
        irq.is_none()
            && !io.has_irq_on(next_line)
            && next_line != self.bus.ppu.visible_lines() + 1
            && !self.hdma_writes_memory()
    }

    /// The loop at `pc` read a status register that is about to change.
    #[cold]
    pub(crate) fn skip_polling(&mut self) {
        let start = self.cpu.pb | u32::from(self.cpu.pc);
        if start & 0xFFF > 0xFF0 || self.cpu.db & 0x40_0000 != 0 {
            return;
        }
        let code: [u8; 7] = std::array::from_fn(|i| self.map.peek(start + i as u32));
        let byte = self.bus_clocks(start);
        let [load, low, high, rest @ ..] = code;
        let m8 = self.cpu.m8;
        match (load, [low, high], rest) {
            // LDA or BIT $4212, BPL or BMI: only the vertical blanking flag matters. The
            // horizontal one left in A is stale, but the next iteration replaces it.
            (0xAD | 0x2C, BLANKING_STATUS, [branch @ (0x10 | 0x30), 0xFB, ..])
                if m8 && self.bus.io.in_vblank == (branch == 0x30) =>
            {
                self.pass_events(&LoopSteps::new(&[3 * byte + 6, 2 * byte + 6]));
                self.idle.dirty = true;
            }
            // BIT $3030, BNE with the GO bit in A.
            (0x2C, GSU_STATUS, [0xD0, 0xFB, ..]) if m8 && self.cpu.a as u8 == GO => {
                if let Some(busy) = self.wait_for_gsu(3 * byte + 6, 5 * byte + 12) {
                    self.cpu.overflow = busy;
                }
            }
            // The same with 16 bits. The high byte also takes back the chip's interrupt,
            // which the iteration that led here has done.
            (0x2C, GSU_STATUS, [0xD0, 0xFB, ..]) if !m8 && self.cpu.a == u16::from(GO) => {
                self.wait_for_gsu(3 * byte + 6, 5 * byte + 18);
            }
            // LDA $3030, AND #$20, BNE.
            (0xAD, GSU_STATUS, [0x29, GO, 0xD0, 0xF9]) if m8 => {
                self.wait_for_gsu(3 * byte + 6, 7 * byte + 12);
            }
            _ => {}
        }
    }

    /// Skips the iterations that would find the SuperFX still running. Its status is read
    /// `read_at` clocks into each iteration of `period` clocks. Returns the ROM buffer's busy
    /// flag at the last read left out, if any were.
    fn wait_for_gsu(&mut self, read_at: i32, period: i32) -> Option<bool> {
        let iterations = self.next_event.saturating_sub(self.clock) / period;
        // Shorter loops would not make the chip catch up on every read.
        if iterations <= 0 || period <= SHARED_LAG {
            return None;
        }
        let Chip::SuperFx(chip) = &mut self.bus.chip else {
            return None;
        };
        if !chip.is_running() {
            return None;
        }
        let first_read = self.clock + read_at - self.bus.chip_clock;
        let last_read = first_read + (iterations - 1) * period;
        let skipped = match chip.run_to_stop(&mut self.map, last_read) {
            // The first read after the chip got there sees it stop.
            Some(stop) if stop < first_read => return None,
            Some(stop) => (stop - first_read) / period + 1,
            None => iterations,
        };
        let synced = first_read + (skipped - 1) * period;
        chip.rebase(synced);
        self.bus.chip_clock += synced;
        self.clock += skipped * period;
        Some(chip.rom_busy())
    }
}

//! What the processor sees of the video chip.

use super::{Video8, FRAME_DONE, VRAM};
use crate::system::System;

/// Cycles after the start of a line from which on a write no longer changes it.
const TOO_LATE: i32 = 22;
/// The same for the registers that are looked at last: mode, name table and backdrop.
const TOO_LATE_FOR_LAST: i32 = 69;

impl Video8 {
    /// Number of the line as the program reads it. It has only eight bits, so it jumps back
    /// once per frame.
    pub fn line_number(&self, line: u16) -> u8 {
        let last = match (self.pal, self.height()) {
            (false, 192) => 0xDA,
            (false, 224) => 0xEA,
            (false, _) => 0x105,
            (true, 192) => 0xF2,
            (true, 224) => 0x102,
            (true, _) => 0x10A,
        };
        if line > last {
            (line.wrapping_sub(self.lines_per_frame())) as u8
        } else {
            line as u8
        }
    }

    pub fn read_status(&mut self) -> u8 {
        let status = self.status;
        self.status &= if self.mode4() { 0 } else { 0x1F };
        self.line_done = false;
        self.half_command = false;
        if self.mode4() {
            status | 0x1F
        } else {
            status
        }
    }

    /// Whether reading the status again gives the same and changes nothing.
    pub fn status_is_quiet(&self) -> bool {
        self.status & (FRAME_DONE | 0x60) == 0 && !self.line_done && !self.half_command
    }

    fn fetch(&mut self) {
        self.read_buffer = self.vram[usize::from(self.address) % VRAM];
        self.address = (self.address + 1) & 0x3FFF;
    }

    pub fn read_data(&mut self) -> u8 {
        self.half_command = false;
        let value = self.read_buffer;
        self.fetch();
        value
    }

    /// `since` counts from the start of the line.
    pub fn write_data(&mut self, value: u8, since: i32) {
        self.draw_before(since, TOO_LATE);
        self.half_command = false;
        self.read_buffer = value;
        if self.command == 3 && self.system != System::Sg1000 {
            self.write_color(value);
        } else {
            let address = usize::from(self.address) % VRAM;
            if self.vram[address] != value {
                self.vram[address] = value;
                self.vram_changed(address);
            }
        }
        self.address = (self.address + 1) & 0x3FFF;
    }

    fn write_color(&mut self, value: u8) {
        let at = usize::from(self.address);
        if self.system == System::GameGear {
            // Colours arrive in pairs of bytes; the second one makes them count.
            if at & 1 == 0 {
                self.color_latch = value;
                return;
            }
            let at = at & 0x3E;
            if self.colors[at..at + 2] == [self.color_latch, value] {
                return;
            }
            self.colors[at] = self.color_latch;
            self.colors[at + 1] = value;
            self.palette[at / 2] = self.color(at / 2);
        } else {
            let at = at & 0x1F;
            if self.colors[at] == value {
                return;
            }
            self.colors[at] = value;
            self.palette[at] = self.color(at);
        }
        self.update_backdrop();
    }

    /// True if this may move the next interrupt or the end of the picture.
    pub fn write_control(&mut self, value: u8, since: i32) -> bool {
        if !self.half_command {
            self.half_command = true;
            self.address = self.address & 0x3F00 | u16::from(value);
            return false;
        }
        self.half_command = false;
        self.command = value >> 6;
        let low = self.address as u8;
        self.address = u16::from(value & 0x3F) << 8 | u16::from(low);
        match self.command {
            0 => self.fetch(),
            2 => return self.write_register(value & 0xF, low, since),
            3 if self.system == System::Sg1000 => {
                return self.write_register(value & 7, low, since);
            }
            _ => {}
        }
        false
    }

    fn write_register(&mut self, number: u8, value: u8, since: i32) -> bool {
        let (number, value) = match (self.system, number & 7) {
            // The older chip has eight registers, and neither mode 4 nor line interrupts.
            (System::Sg1000, 0) => (0, value & 3),
            (System::Sg1000, number) => (number, value),
            _ => (number, value),
        };
        let too_late = if matches!(number, 1 | 2 | 7) {
            TOO_LATE_FOR_LAST
        } else {
            TOO_LATE
        };
        self.draw_before(since, too_late);
        let register = &mut self.registers[usize::from(number)];
        let changed = std::mem::replace(register, value) != value;
        if changed {
            match number {
                0 | 1 | 5 => {
                    self.rows.stale = true;
                    self.update_backdrop();
                }
                7 => self.update_backdrop(),
                _ => {}
            }
        }
        changed && matches!(number, 0 | 1 | 10)
    }
}

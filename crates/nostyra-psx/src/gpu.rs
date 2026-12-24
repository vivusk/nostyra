//! The GPU's ports: status, commands, and what the display shows.

use nostyra_core_kit::state_fields;

use crate::beam::Beam;

pub struct Gpu {
    pub beam: Beam,
    /// The display settings as in the status register.
    status: u32,
    /// What a read of the data port gives.
    latch: u32,
    /// When the last command is done.
    busy_until: u64,
    /// A command that is not complete yet.
    command: [u32; 16],
    received: u32,
}
state_fields!(Gpu: beam, status, latch, busy_until, command, received);

mod status {
    pub const DISPLAY_OFF: u32 = 1 << 23;
    pub const INTERRUPT: u32 = 1 << 24;
    pub const RESET: u32 = 0x1480_2000;
    /// The bits that settings change.
    pub const KEPT: u32 = 0x61FF_D7FF;
}

impl Gpu {
    pub fn new(pal: bool) -> Self {
        Self {
            beam: Beam::new(pal),
            status: status::RESET & status::KEPT,
            latch: 0,
            busy_until: 0,
            command: [0; 16],
            received: 0,
        }
    }

    pub fn busy_until(&self) -> u64 {
        self.busy_until
    }

    pub fn takes_dma(&self) -> bool {
        self.status >> 29 & 3 != 0
    }

    pub fn read_data(&mut self) -> u32 {
        self.latch
    }

    pub fn read_status(&self, now: u64) -> u32 {
        let mut value = self.status | 1 << 13;
        let is_idle = now >= self.busy_until;
        value |= u32::from(is_idle) << 26 | u32::from(is_idle) << 28;
        value |= match self.status >> 29 & 3 {
            0 => 0,
            1 => 1,
            2 => u32::from(is_idle),
            _ => 0,
        } << 25;
        let (line, _) = self.beam.position(now);
        if !self.beam.in_vertical_blank(line) {
            let odd = if self.beam.interlaced {
                self.beam.odd
            } else {
                line & 1 != 0
            };
            value |= u32::from(odd) << 31;
        }
        value
    }

    /// GP0.
    pub fn write_command(&mut self, _word: u32, _now: u64) {}

    /// GP1.
    pub fn write_control(&mut self, value: u32, now: u64) {
        match value >> 24 & 0x3F {
            0 => {
                self.status = status::RESET & status::KEPT;
                self.received = 0;
                self.busy_until = now;
                self.beam.horizontal = [0x200, 0x200 + 2560];
                self.beam.vertical = [0x10, 0x100];
                self.set_mode(0, now);
            }
            1 => {
                self.received = 0;
                self.busy_until = now;
            }
            2 => self.status &= !status::INTERRUPT,
            3 => {
                self.status = self.status & !status::DISPLAY_OFF | (value & 1) << 23;
            }
            4 => self.status = self.status & !(3 << 29) | (value & 3) << 29,
            6 => self.beam.horizontal = [value & 0xFFF, value >> 12 & 0xFFF],
            7 => self.beam.vertical = [value & 0x3FF, value >> 10 & 0x3FF],
            8 => self.set_mode(value, now),
            _ => {}
        }
    }

    fn set_mode(&mut self, value: u32, now: u64) {
        self.status = self.status & !0x7F_4000
            | (value & 0x3F) << 17
            | (value >> 6 & 1) << 16
            | (value >> 7 & 1) << 14;
        self.beam.set_standard(value & 8 != 0, now);
        self.beam.interlaced = value & 0x20 != 0;
        self.beam.divider = if value & 0x40 != 0 {
            7
        } else {
            [10, 8, 5, 4][value as usize & 3]
        };
    }

    pub fn repair(&mut self, now: u64) {
        self.status &= status::KEPT;
        self.received = self.received.min(15);
        self.busy_until = self.busy_until.min(now + (1 << 26));
        self.beam.repair(now);
    }
}

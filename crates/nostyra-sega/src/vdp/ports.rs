//! What the processors see of the chip.

use super::*;

/// Targets of the data port, the lower bits of the command code.
const VRAM_READ: u8 = 0;
const VRAM_WRITE: u8 = 1;
const CRAM_WRITE: u8 = 3;
const VSRAM_READ: u8 = 4;
const VSRAM_WRITE: u8 = 5;
const CRAM_READ: u8 = 8;
const VRAM_READ_BYTE: u8 = 12;
/// Bit of the code that asks for a DMA.
const DMA: u8 = 0x20;

/// Bits that exist in the colour and scroll memories.
const CRAM_BITS: u16 = 0x0EEE;
const VSRAM_BITS: u16 = 0x07FF;

/// What a write to the control port leaves to the caller.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Nothing,
    /// Interrupts may have been switched on or off.
    CheckInterrupts,
    /// Copy from the processor's memory: see [`Vdp::next_chunk`].
    Copy,
}

impl Vdp {
    pub fn read_status(&mut self, now: i32) -> u16 {
        self.catch_up(now);
        self.half_command = false;
        let mut status = self.time_status(now) | std::mem::take(&mut self.flags);
        status |= if self.pal { PAL } else { 0 };
        if self.frame_interrupt {
            status |= FRAME_DONE;
        }
        if self.odd_field && self.registers[12] & 2 != 0 {
            status |= ODD_FIELD;
        }
        // The rest is what was on the bus before.
        status | 0x3400
    }

    /// Until when reading the status gives the same; it must have just been read.
    pub fn status_stable(&self, now: i32) -> i32 {
        self.status_stable_until(now)
    }

    pub fn read_position(&mut self, now: i32) -> u16 {
        self.catch_up(now);
        self.latched_position
            .unwrap_or_else(|| self.position_word(now))
    }

    /// Returns what the caller has to do.
    pub fn write_control(&mut self, value: u16, now: i32) -> Request {
        self.catch_up(now);
        if self.half_command {
            self.half_command = false;
            self.address = self.address & 0x3FFF | u32::from(value & 7) << 14;
            self.code = self.code & 3 | (value >> 2 & 0x3C) as u8;
            return self.start_dma(now);
        }
        // The first word counts even if the second never comes.
        self.code = self.code & 0x3C | (value >> 14) as u8;
        self.address = self.address & 0x1_C000 | u32::from(value & 0x3FFF);
        if value & 0xC000 == 0x8000 {
            return self.write_register(usize::from(value >> 8 & 0x1F), value as u8, now);
        }
        self.half_command = true;
        Request::Nothing
    }

    fn write_register(&mut self, register: usize, value: u8, now: i32) -> Request {
        let old = match self.registers.get(register) {
            // Without mode 5 only the first eleven registers exist.
            Some(_) if register > 10 && self.registers[1] & 4 == 0 => return Request::Nothing,
            Some(&old) if old != value => old,
            _ => return Request::Nothing,
        };
        self.registers[register] = value;
        match register {
            0 if (old ^ value) & 2 != 0 => {
                self.latched_position = (value & 2 != 0).then(|| self.position_word(now));
            }
            1 if (old ^ value) & 0x40 != 0 => self.display_switched(now),
            5 | 12 => self.rows.stale = true,
            7 => self.update_backdrop(),
            _ => {}
        }
        if matches!(register, 0 | 1 | 10 | 12) {
            Request::CheckInterrupts
        } else {
            Request::Nothing
        }
    }

    fn start_dma(&mut self, now: i32) -> Request {
        if self.code & DMA == 0 || self.registers[1] & 0x10 == 0 {
            if matches!(
                self.code & 0x1F,
                VRAM_READ | VSRAM_READ | CRAM_READ | VRAM_READ_BYTE
            ) {
                self.prefetch();
            }
            return Request::Nothing;
        }
        match self.registers[23] >> 6 {
            2 => self.fill_waits = true,
            3 => self.copy_within(now),
            _ => return Request::Copy,
        }
        Request::Nothing
    }

    fn next_address(&mut self) {
        self.address = (self.address + u32::from(self.registers[15])) & 0x1_FFFF;
    }

    fn prefetch(&mut self) {
        let old = self.read_buffer;
        self.read_buffer = match self.code & 0x1F {
            VRAM_READ => self.vram_word(self.address),
            VRAM_READ_BYTE => old & 0xFF00 | u16::from(self.vram_byte(self.address ^ 1)),
            CRAM_READ => old & !CRAM_BITS | self.cram[self.address as usize >> 1 & 63],
            VSRAM_READ => {
                let at = self.address as usize >> 1 & 63;
                old & !VSRAM_BITS | self.vsram[if at < 40 { at } else { 0 }]
            }
            _ => old,
        };
        self.next_address();
    }

    pub fn read_data(&mut self, now: i32) -> u16 {
        self.catch_up(now);
        self.half_command = false;
        let value = self.read_buffer;
        self.prefetch();
        value
    }

    /// Returns the time at which the processor can go on.
    pub fn write_data(&mut self, value: u16, now: i32) -> i32 {
        self.catch_up(now);
        self.half_command = false;
        let now = self.queue(now);
        if self.fill_waits {
            self.fill_waits = false;
            self.fill(value, now);
        } else {
            self.store(value);
        }
        now
    }

    /// Puts a write into the queue of four; a full one makes the processor wait.
    #[inline]
    fn queue(&mut self, now: i32) -> i32 {
        let now = now.max(self.fifo[0]);
        let start = now.max(self.fifo[3]);
        // Video memory takes a word in two halves.
        let accesses = if self.code & 0xF == VRAM_WRITE { 2 } else { 1 };
        self.fifo.copy_within(1.., 0);
        self.fifo[3] = start + accesses * self.slot(start);
        now
    }

    /// Writes a word to where the command points.
    #[inline]
    pub(super) fn store(&mut self, value: u16) {
        match self.code & 0xF {
            VRAM_WRITE => {
                let value = if self.address & 1 != 0 {
                    value.swap_bytes()
                } else {
                    value
                };
                self.write_vram_word(self.address, value);
            }
            CRAM_WRITE => self.write_cram(self.address as usize >> 1 & 63, value & CRAM_BITS),
            VSRAM_WRITE => {
                let cell = &mut self.vsram[self.address as usize >> 1 & 63];
                if *cell != value & VSRAM_BITS {
                    *cell = value & VSRAM_BITS;
                    self.vsram_changes = self.vsram_changes.wrapping_add(1);
                }
            }
            _ => {}
        }
        self.next_address();
    }

    #[inline]
    pub(super) fn vram_word(&self, address: u32) -> u16 {
        let long = self.vram[address as usize >> 2 & 0x3FFF];
        (long >> (16 - (address & 2) * 8)) as u16
    }

    pub(super) fn vram_byte(&self, address: u32) -> u8 {
        self.vram[address as usize >> 2 & 0x3FFF].to_be_bytes()[address as usize & 3]
    }

    /// The address' lowest bit does not count.
    #[inline]
    pub(super) fn write_vram_word(&mut self, address: u32, value: u16) {
        let shift = 16 - (address & 2) * 8;
        self.write_vram_bits(address, u32::from(value) << shift, 0xFFFF << shift);
    }

    pub(super) fn write_vram_byte(&mut self, address: u32, value: u8) {
        let shift = 24 - (address & 3) * 8;
        self.write_vram_bits(address, u32::from(value) << shift, 0xFF << shift);
    }

    #[inline]
    fn write_vram_bits(&mut self, address: u32, value: u32, bits: u32) {
        let at = address as usize >> 2 & 0x3FFF;
        let old = self.vram[at];
        let new = old & !bits | value;
        // The chip's copy may differ from an unchanged entry after the table has moved.
        if address & 4 == 0 {
            self.update_sprite_table(at, new, bits);
        }
        if new != old {
            self.vram[at] = new;
            self.changed_pages |= 1 << (at >> 8);
        }
    }

    fn write_cram(&mut self, number: usize, value: u16) {
        if self.cram[number] != value {
            self.cram[number] = value;
            self.set_color(number);
        }
    }
}

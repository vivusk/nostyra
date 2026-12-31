//! Reads and writes of the processor. Memory keeps the console's byte order.

use crate::console::Console;
use crate::cpu::msr;
#[cfg(target_arch = "wasm32")]
use crate::jit::sites;
use crate::model::{place_of, RAM_BYTES};

pub const CACHE_BYTES: usize = 16 * 1024;
/// The first digit of addresses in the locked cache.
pub const LOCKED: u32 = 0xE;
const HARDWARE: u32 = 0x0C00_0000;
const FIFO: u32 = 0x0C00_8000;
const EFB: u32 = 0x0800_0000;

/// Where an address leads.
enum Place {
    Ram(usize),
    /// The half of the data cache that a program may lock and use as memory.
    Cache(usize),
    Hardware(u32),
}

macro_rules! access {
    ($read:ident, $write:ident, $read_far:ident, $write_far:ident, $type:ty, $bytes:literal) => {
        #[inline(always)]
        pub fn $read(&mut self, at: u32) -> $type {
            if at >> 28 != LOCKED {
                let place = place_of(self.physical(at));
                if let Some(b) = self.ram.get(place..place + $bytes) {
                    return <$type>::from_be_bytes(b.try_into().unwrap_or_default());
                }
            }
            self.$read_far(at)
        }

        #[inline(never)]
        fn $read_far(&mut self, at: u32) -> $type {
            match self.place(at) {
                Place::Ram(at) => match self.ram.get(at..at + $bytes) {
                    Some(b) => <$type>::from_be_bytes(b.try_into().unwrap_or_default()),
                    None => 0,
                },
                Place::Cache(at) => match self.cache.get(at..at + $bytes) {
                    Some(b) => <$type>::from_be_bytes(b.try_into().unwrap_or_default()),
                    None => 0,
                },
                Place::Hardware(at) => self.hardware_read(at, $bytes) as $type,
            }
        }

        #[inline(always)]
        pub fn $write(&mut self, at: u32, value: $type) {
            if at >> 28 != LOCKED && !self.rounds.watching {
                let place = place_of(self.physical(at));
                if let Some(b) = self.ram.get_mut(place..place + $bytes) {
                    b.copy_from_slice(&value.to_be_bytes());
                    return;
                }
            }
            self.$write_far(at, value);
        }

        #[inline(never)]
        fn $write_far(&mut self, at: u32, value: $type) {
            match self.place(at) {
                Place::Ram(at) => {
                    if self.rounds.watching {
                        self.keep_word(at, $bytes);
                    }
                    if let Some(b) = self.ram.get_mut(at..at + $bytes) {
                        b.copy_from_slice(&value.to_be_bytes());
                    }
                }
                Place::Cache(at) => {
                    self.rounds.reached_out = true;
                    if let Some(b) = self.cache.get_mut(at..at + $bytes) {
                        b.copy_from_slice(&value.to_be_bytes());
                    }
                }
                Place::Hardware(at) => self.hardware_write(at, u64::from(value), $bytes),
            }
        }
    };
}

impl Console {
    /// The operating system of the console maps memory at 0x8000_0000, and without the
    /// cache at 0xC000_0000. For everything else see `pages`.
    #[inline(always)]
    pub fn physical(&self, at: u32) -> u32 {
        if self.cpu.msr & msr::DR == 0 {
            at
        } else {
            at & 0x3FFF_FFFF
        }
    }

    fn place(&mut self, at: u32) -> Place {
        if at >> 28 == LOCKED {
            #[cfg(target_arch = "wasm32")]
            self.sites.note(self.cpu.pc, sites::CACHE);
            return Place::Cache(at as usize & (CACHE_BYTES - 1));
        }
        let physical = self.physical(at);
        let place = place_of(physical);
        if place < self.ram.len() {
            return Place::Ram(place);
        }
        let window = self.cpu.msr & msr::DR == 0 || at >> 28 & 0xB == 8;
        if window {
            Place::Hardware(physical)
        } else if let Some(place) = self.page(at) {
            Place::Ram(place as usize)
        } else {
            Place::Hardware(physical)
        }
    }

    access!(read8, write8, read_far8, write_far8, u8, 1);
    access!(read16, write16, read_far16, write_far16, u16, 2);
    access!(read32, write32, read_far32, write_far32, u32, 4);
    access!(read64, write64, read_far64, write_far64, u64, 8);

    fn hardware_read(&mut self, at: u32, bytes: u32) -> u64 {
        self.catch_up();
        self.rounds.reached_out = true;
        if at & 0xFC00_0000 == EFB {
            return self.peek(at, bytes);
        }
        if at & 0xFFFF_0000 != HARDWARE {
            if self.wii.is_some() {
                if bytes == 8 {
                    return self.hardware_read(at, 4) << 32 | self.hardware_read(at + 4, 4);
                }
                if let Some(word) = self.wii_read32(at & !3) {
                    let below = 32 - (at & 3) * 8 - bytes * 8;
                    return u64::from(word) >> below & ((1 << (bytes * 8)) - 1);
                }
            }
            let pc = self.cpu.pc;
            self.note(|| format!("read of {at:08X} before {pc:08X}"));
            return 0;
        }
        match bytes {
            1 => {
                let half = self.register_read(at & 0xFFFE);
                u64::from(if at & 1 == 0 { half >> 8 } else { half & 0xFF })
            }
            2 => u64::from(self.register_read(at & 0xFFFE)),
            4 => u64::from(self.register_read32(at & 0xFFFC)),
            _ => self.hardware_read(at, 4) << 32 | self.hardware_read(at + 4, 4),
        }
    }

    fn hardware_write(&mut self, at: u32, value: u64, bytes: u32) {
        self.catch_up();
        self.rounds.reached_out = true;
        if at & !31 == FIFO {
            #[cfg(target_arch = "wasm32")]
            self.sites.note(self.cpu.pc, sites::PIPE);
            return self.gather(value, bytes as usize);
        }
        if at & 0xFFFF_0000 != HARDWARE {
            if self.wii.is_some() && self.wii_write(at, value, bytes).is_some() {
                return;
            }
            if at & 0xFC00_0000 != EFB {
                let pc = self.cpu.pc;
                self.note(|| format!("write to {at:08X} before {pc:08X}"));
            }
            return;
        }
        match bytes {
            2 => self.register_write(at & 0xFFFE, value as u16),
            4 => self.register_write32(at & 0xFFFC, value as u32),
            8 => {
                self.hardware_write(at, value >> 32, 4);
                self.hardware_write(at + 4, value & 0xFFFF_FFFF, 4);
            }
            _ => self.note(|| format!("write of {bytes} bytes to {at:08X}")),
        }
    }

    fn wii_write(&mut self, at: u32, value: u64, bytes: u32) -> Option<()> {
        match bytes {
            4 => self.wii_write32(at & !3, value as u32),
            8 => {
                self.wii_write32(at, (value >> 32) as u32)?;
                self.wii_write32(at + 4, value as u32)
            }
            _ => None,
        }
    }

    /// A stretch of memory for devices that copy by themselves.
    pub fn ram_block(&mut self, at: u32, bytes: usize) -> Option<&mut [u8]> {
        self.rounds.end();
        let at = place_of(at & 0x3FFF_FFFF);
        let end = at.checked_add(bytes)?;
        // The Wii's second memory comes next here, but is somewhere else for programs.
        if at < RAM_BYTES && end > RAM_BYTES {
            return None;
        }
        self.ram.get_mut(at..end)
    }
}

//! The memory map: what lies where, and how long it takes to get there.
//!
//! RAM is reached on a short path. Everything else, and every fault, goes through
//! `*_elsewhere`.

use crate::console::Console;
use crate::cpu::{cop0, exception, status};

pub const RAM: usize = 0x20_0000;
pub const SCRATCHPAD: usize = 0x400;
pub const ROM: usize = 0x8_0000;

/// Set in [`Memory::isolate`] while the cache is cut off from memory, which keeps every
/// access off the short path.
pub const ISOLATED: u32 = 0x4000_0000;

pub struct Memory {
    pub ram: Box<[u8; RAM]>,
    pub scratchpad: [u8; SCRATCHPAD],
    pub rom: Box<[u8; ROM]>,
    pub isolate: u32,
}

/// A zeroed block on the heap that never was on the stack.
pub fn zeroed<T: Copy + Default, const N: usize>() -> Box<[T; N]> {
    match vec![T::default(); N].into_boxed_slice().try_into() {
        Ok(block) => block,
        Err(_) => unreachable!("the length is N"),
    }
}

/// An access of 1, 2 or 4 bytes.
pub trait Size: Copy {
    const BYTES: u32;
    fn read(memory: &[u8], at: usize) -> u32;
    fn write(memory: &mut [u8], at: usize, value: u32);
}

macro_rules! size {
    ($name:ident, $kind:ty, $bytes:literal) => {
        #[derive(Clone, Copy)]
        pub struct $name;
        impl Size for $name {
            const BYTES: u32 = $bytes;
            #[inline(always)]
            fn read(memory: &[u8], at: usize) -> u32 {
                match memory[at..].first_chunk() {
                    Some(&bytes) => <$kind>::from_le_bytes(bytes).into(),
                    None => 0,
                }
            }
            #[inline(always)]
            fn write(memory: &mut [u8], at: usize, value: u32) {
                if let Some(target) = memory[at..].first_chunk_mut() {
                    *target = (value as $kind).to_le_bytes();
                }
            }
        }
    };
}
size!(Byte, u8, 1);
size!(Half, u16, 2);
size!(Word, u32, 4);

/// Bits that say an address is not in RAM, or not aligned.
const fn off_path<S: Size>() -> u32 {
    0x5F80_0000 | (S::BYTES - 1)
}

/// Cycles that a load from RAM takes on top of the instruction.
pub const RAM_WAIT: u64 = 4;

impl Memory {
    pub fn new() -> Self {
        Self {
            ram: zeroed(),
            scratchpad: [0; SCRATCHPAD],
            rom: zeroed(),
            isolate: 0,
        }
    }

    /// Whether an access goes to RAM without further ado.
    #[inline(always)]
    fn is_near<S: Size>(&self, address: u32) -> bool {
        // RAM is seen at 0, 0x80000000 and 0xA0000000, but not at 0x20000000.
        (address | self.isolate) & off_path::<S>() == 0 && address >> 29 != 1
    }

    pub fn word(&self, address: u32) -> u32 {
        Word::read(&self.ram[..], address as usize & (RAM - 4))
    }

    pub fn set_isolation(&mut self, status: u32) {
        self.isolate = if status & status::ISOLATE_CACHE != 0 {
            ISOLATED
        } else {
            0
        };
    }
}

impl Console {
    /// Reads for the program. `now` is the time of the instruction; waiting is added to
    /// `self.clock`. The error is the number of an exception.
    #[inline(always)]
    pub(crate) fn load<S: Size>(&mut self, address: u32, now: u64) -> Result<u32, u32> {
        if self.memory.is_near::<S>(address) {
            self.clock += RAM_WAIT;
            let at = address as usize & (RAM - S::BYTES as usize);
            return Ok(S::read(&self.memory.ram[..], at));
        }
        self.load_elsewhere::<S>(address, now)
    }

    #[inline(always)]
    pub(crate) fn store<S: Size>(&mut self, address: u32, value: u32, now: u64) -> Result<(), u32> {
        if self.memory.is_near::<S>(address) {
            let at = address as usize & (RAM - S::BYTES as usize);
            S::write(&mut self.memory.ram[..], at, value);
            self.code.written(at);
            return Ok(());
        }
        self.store_elsewhere::<S>(address, value, now)
    }

    #[inline(never)]
    fn load_elsewhere<S: Size>(&mut self, address: u32, now: u64) -> Result<u32, u32> {
        if address & (S::BYTES - 1) != 0 {
            self.cpu.cop0[cop0::BAD_ADDRESS] = address;
            return Err(exception::ADDRESS_LOAD);
        }
        let physical = address & 0x1FFF_FFFF;
        match address >> 29 {
            0 | 4 if physical & 0xFFFF_FC00 == 0x1F80_0000 => {
                let at = physical as usize & (SCRATCHPAD - 1);
                return Ok(S::read(&self.memory.scratchpad, at));
            }
            _ if self.memory.isolate != 0 => return Ok(0),
            0 | 4 | 5 => {}
            7 if address & !3 == 0xFFFE_0130 => {
                self.clock += 1;
                return Ok(self.code.cache_control);
            }
            _ => return Err(exception::BUS_DATA),
        }
        let (wait, value) = match physical {
            0..=0x007F_FFFF => {
                let at = physical as usize & (RAM - S::BYTES as usize);
                (RAM_WAIT, S::read(&self.memory.ram[..], at))
            }
            0x1FC0_0000..=0x1FC7_FFFF => {
                let at = physical as usize & (ROM - S::BYTES as usize);
                (rom_wait::<S>(), S::read(&self.memory.rom[..], at))
            }
            0x1F80_1000..=0x1F80_1FFF => {
                self.catch_up(now);
                (
                    io_wait::<S>(physical),
                    self.read_io(physical, S::BYTES, now) & mask::<S>(),
                )
            }
            // Nothing is plugged into the expansion ports.
            0x1F00_0000..=0x1F7F_FFFF => (rom_wait::<S>(), mask::<S>()),
            0x1F80_2000..=0x1F80_3FFF => ([10, 25, 0, 55][S::BYTES as usize - 1], mask::<S>()),
            0x1FA0_0000..=0x1FBF_FFFF => ([5, 5, 0, 9][S::BYTES as usize - 1], mask::<S>()),
            _ => return Err(exception::BUS_DATA),
        };
        self.clock += wait;
        Ok(value)
    }

    #[inline(never)]
    fn store_elsewhere<S: Size>(&mut self, address: u32, value: u32, now: u64) -> Result<(), u32> {
        if address & (S::BYTES - 1) != 0 {
            self.cpu.cop0[cop0::BAD_ADDRESS] = address;
            return Err(exception::ADDRESS_STORE);
        }
        let physical = address & 0x1FFF_FFFF;
        match address >> 29 {
            _ if self.memory.isolate != 0 => {
                self.code.drop_line(address);
                return Ok(());
            }
            0 | 4 if physical & 0xFFFF_FC00 == 0x1F80_0000 => {
                let at = physical as usize & (SCRATCHPAD - 1);
                S::write(&mut self.memory.scratchpad, at, value);
                return Ok(());
            }
            0 | 4 | 5 => {}
            7 if address & !3 == 0xFFFE_0130 => {
                self.code.cache_control = value;
                return Ok(());
            }
            _ => return Err(exception::BUS_DATA),
        }
        match physical {
            0..=0x007F_FFFF => {
                let at = physical as usize & (RAM - S::BYTES as usize);
                S::write(&mut self.memory.ram[..], at, value);
                self.code.written(at);
            }
            0x1F80_1000..=0x1F80_1FFF => {
                self.catch_up(now);
                self.write_io(physical, value, S::BYTES, now);
            }
            0x1F00_0000..=0x1F7F_FFFF | 0x1F80_2000..=0x1F80_3FFF | 0x1FA0_0000..=0x1FC7_FFFF => {}
            _ => return Err(exception::BUS_DATA),
        }
        Ok(())
    }
}

fn mask<S: Size>() -> u32 {
    u32::MAX >> (32 - 8 * S::BYTES)
}

fn rom_wait<S: Size>() -> u64 {
    [6, 12, 0, 24][S::BYTES as usize - 1]
}

fn io_wait<S: Size>(physical: u32) -> u64 {
    match physical {
        0x1F80_1800..=0x1F80_1803 => [7, 13, 0, 25][S::BYTES as usize - 1],
        0x1F80_1C00..=0x1F80_1FFF => [17, 17, 0, 38][S::BYTES as usize - 1],
        _ => 2,
    }
}

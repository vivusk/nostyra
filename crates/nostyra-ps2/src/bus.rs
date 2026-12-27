//! What the main processor finds at an address.

use crate::console::Console;
use crate::ee::cpu::Quad;

pub const RAM_BYTES: usize = 32 << 20;
/// The scratchpad lies behind main memory.
pub const SCRATCH_BYTES: usize = 16 << 10;
/// Room behind everything, so that reading eight bytes at the last address is no fault.
const SLACK: usize = 16;
pub const MEMORY_BYTES: usize = RAM_BYTES + SCRATCH_BYTES + SLACK;
const SCRATCH: u32 = 0x7000_0000;

/// Where an address lies in main memory or the scratchpad.
#[inline(always)]
pub fn place(at: u32) -> Option<usize> {
    // The kernel maps memory a second time at 0x30000000, for writes that are gathered.
    if at >> 28 == 3 {
        return Some((at as usize) & (RAM_BYTES - 1));
    }
    let physical = (at & 0x1FFF_FFFF) as usize;
    if physical < RAM_BYTES {
        return Some(physical);
    }
    if at & 0xF000_0000 == SCRATCH {
        return Some(RAM_BYTES + (at as usize & (SCRATCH_BYTES - 1)));
    }
    None
}

macro_rules! access {
    ($read:ident $write:ident $type:ty, $bytes:literal) => {
        #[inline(always)]
        pub fn $read(&mut self, at: u32) -> $type {
            if let Some(place) = place(at) {
                let mut bytes = [0; $bytes];
                bytes.copy_from_slice(&self.memory[place..place + $bytes]);
                return <$type>::from_le_bytes(bytes);
            }
            self.read_hardware(at, $bytes) as $type
        }

        #[inline(always)]
        pub fn $write(&mut self, at: u32, value: $type) {
            if let Some(place) = place(at) {
                self.memory[place..place + $bytes].copy_from_slice(&value.to_le_bytes());
                return;
            }
            self.write_hardware(at, $bytes, u64::from(value));
        }
    };
}

impl Console {
    access!(read8 write8 u8, 1);
    access!(read16 write16 u16, 2);
    access!(read32 write32 u32, 4);
    access!(read64 write64 u64, 8);

    #[inline(always)]
    pub fn read128(&mut self, at: u32) -> Quad {
        match place(at) {
            Some(place) => quad(&self.memory[place..place + 16]),
            None => self.read_hardware_quad(at),
        }
    }

    #[inline(always)]
    pub fn write128(&mut self, at: u32, value: Quad) {
        match place(at) {
            Some(place) => self.memory[place..place + 16].copy_from_slice(&bytes(value)),
            None => self.write_hardware_quad(at, value),
        }
    }

    /// The instruction at an address; nothing but `nop` outside of memory.
    #[inline(always)]
    pub fn code_at(&self, pc: u32) -> u32 {
        place(pc).map_or(0, |at| {
            let b = &self.memory[at..at + 4];
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        })
    }

    /// Text up to a zero byte.
    pub fn text(&self, at: u32) -> String {
        let Some(start) = place(at) else {
            return String::new();
        };
        let bytes = &self.memory[start..(start + 1024).min(MEMORY_BYTES)];
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    }

    /// A stretch of main memory as the DMA controller sees it: bit 31 is the scratchpad.
    pub fn stretch(&mut self, at: u32, bytes: usize) -> Option<&mut [u8]> {
        let start = if at >> 31 != 0 {
            RAM_BYTES + (at as usize & (SCRATCH_BYTES - 1))
        } else {
            place(at)?
        };
        self.memory.get_mut(start..start + bytes)
    }
}

pub fn quad(b: &[u8]) -> Quad {
    let mut both = [0u8; 16];
    both.copy_from_slice(&b[..16]);
    let value = u128::from_le_bytes(both);
    Quad([value as u64, (value >> 64) as u64])
}

pub fn bytes(value: Quad) -> [u8; 16] {
    (u128::from(value.0[0]) | u128::from(value.0[1]) << 64).to_le_bytes()
}

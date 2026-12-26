//! Memory besides the main one: video memory and that in the processor.

use crate::ge::Ge;
use crate::memory::{plain, zeroed, SCRATCH, SCRATCH_START};
use crate::profile::Profile;
use crate::vram::in_vram;

pub struct Bus {
    pub scratch: Box<[u8; SCRATCH]>,
    pub ge: Ge,
    pub profile: Profile,
    /// How often a program used a place where nothing is, and the last one.
    pub misses: u64,
    pub last_miss: u32,
}

impl Bus {
    pub fn new() -> Self {
        Self {
            scratch: zeroed!(u8, SCRATCH),
            ge: Ge::new(),
            profile: Profile::default(),
            misses: 0,
            last_miss: 0,
        }
    }

    fn miss(&mut self, address: u32) {
        self.misses += 1;
        self.last_miss = address;
    }

    /// Where a block is in the processor's memory.
    pub fn in_scratch(address: u32, size: usize) -> Option<usize> {
        let place = plain(address).wrapping_sub(SCRATCH_START) as usize;
        (place <= SCRATCH - size).then_some(place)
    }

    #[inline(never)]
    pub fn load(&mut self, address: u32, size: u32) -> u32 {
        if let Some(place) = in_vram(address, size as usize) {
            return self.ge.load(place, size);
        }
        let Some(place) = Self::in_scratch(address, size as usize) else {
            self.miss(address);
            return 0;
        };
        let mut bytes = [0; 4];
        bytes[..size as usize].copy_from_slice(&self.scratch[place..place + size as usize]);
        u32::from_le_bytes(bytes)
    }

    #[inline(never)]
    pub fn store(&mut self, address: u32, size: u32, value: u32) {
        if let Some(place) = in_vram(address, size as usize) {
            self.ge.store(place, size, value);
        } else if let Some(place) = Self::in_scratch(address, size as usize) {
            let bytes = &value.to_le_bytes()[..size as usize];
            self.scratch[place..place + size as usize].copy_from_slice(bytes);
        } else {
            self.miss(address);
        }
    }

    pub fn load_quad(&mut self, address: u32) -> u128 {
        (0..4).fold(0, |quad, i| {
            quad | u128::from(self.load(address + 4 * i, 4)) << (32 * i)
        })
    }
}

impl Default for Bus {
    fn default() -> Self {
        Self::new()
    }
}

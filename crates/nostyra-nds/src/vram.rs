//! The nine banks of video memory and who sees them.

use nostyra_core_kit::state_fields;

use crate::memory::{Memory, EMPTY, MERGED, VRAM, VRAM_SIZE};

pub const BANKS: usize = 9;
const BLOCK_BITS: u32 = 14;
/// Where the banks lie in video memory, and their sizes.
const PLACES: [usize; BANKS] = [
    0, 0x2_0000, 0x4_0000, 0x6_0000, 0x8_0000, 0x9_0000, 0x9_4000, 0x9_8000, 0xA_0000,
];
const SIZES: [usize; BANKS] = [
    0x2_0000, 0x2_0000, 0x2_0000, 0x2_0000, 0x1_0000, 0x4000, 0x4000, 0x8000, 0x4000,
];

/// The banks that lie at each 16 KiB of a region: bit n is bank n.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Vram {
    /// VRAMCNT_A to VRAMCNT_I.
    pub control: [u8; BANKS],
    /// What the processors and the 2D units see. Follows from `control`.
    pub regions: Regions,
    pub views: Views,
    /// Where banks lie on top of each other: the banks, the block's address, and the place of
    /// the copy with all of them.
    overlaps: Vec<(u16, u32, usize)>,
}

state_fields!(Vram: control);

/// For the 2D units: the place of each 16 KiB in memory. Blocks without a bank are empty.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Views {
    pub background: [[u32; 32]; 2],
    pub sprites: [[u32; 16]; 2],
    pub background_palettes: [[u32; 2]; 2],
    pub sprite_palettes: [u32; 2],
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Regions {
    pub background: [[u16; 32]; 2],
    pub sprites: [[u16; 16]; 2],
    pub background_palettes: [[u16; 2]; 2],
    pub sprite_palettes: [u16; 2],
    /// By 128 KiB.
    pub textures: [u16; 4],
    pub texture_palettes: [u16; 6],
    pub arm7: [u16; 16],
    /// Banks that only the processor sees.
    pub plain: u16,
}

impl Vram {
    /// The place in memory of what lies at an address of a bank.
    #[inline(always)]
    pub fn place(bank: usize, address: u32) -> usize {
        VRAM + PLACES[bank % BANKS] + (address as usize & (SIZES[bank % BANKS] - 1))
    }

    /// Works out the regions from the registers.
    pub fn arrange(&mut self) {
        let mut regions = Regions::default();
        for (bank, &control) in self.control.iter().enumerate() {
            if control & 0x80 == 0 {
                continue;
            }
            let bit = 1 << bank;
            let offset = usize::from(control >> 3 & 3);
            let mode = control & if matches!(bank, 0 | 1 | 7 | 8) { 3 } else { 7 };
            // F and G count in steps of 16 and 64 KiB.
            let small = (offset & 1) + (offset & 2) * 2;
            let add = |blocks: &mut [u16], first: usize, count: usize| {
                for block in blocks.iter_mut().skip(first).take(count) {
                    *block |= bit;
                }
            };
            // The small banks do not look at every bit of the address, and so appear again
            // further on. Games count on it.
            let add_twice = |blocks: &mut [u16], first: usize, count: usize, next: usize| {
                add(blocks, first, count);
                add(blocks, first + next, count);
            };
            match (bank, mode) {
                (_, 0) => regions.plain |= bit,
                (0..=3, 1) => add(&mut regions.background[0], offset * 8, 8),
                (0 | 1, 2) => add(&mut regions.sprites[0], (offset & 1) * 8, 8),
                (2 | 3, 2) => add(&mut regions.arm7, (offset & 1) * 8, 8),
                (0..=3, 3) => regions.textures[offset] |= bit,
                (2, 4) => add(&mut regions.background[1], 0, 8),
                (3, 4) => add(&mut regions.sprites[1], 0, 8),
                (4, 1) => add(&mut regions.background[0], 0, 4),
                (4, 2) => add(&mut regions.sprites[0], 0, 4),
                (4, 3) => add(&mut regions.texture_palettes, 0, 4),
                (4, 4) => add(&mut regions.background_palettes[0], 0, 2),
                (5 | 6, 1) => add_twice(&mut regions.background[0], small, 1, 2),
                (5 | 6, 2) => add_twice(&mut regions.sprites[0], small, 1, 2),
                (5 | 6, 3) => add(&mut regions.texture_palettes, small, 1),
                (5 | 6, 4) => add(&mut regions.background_palettes[0], offset & 1, 1),
                (5 | 6, 5) => regions.sprite_palettes[0] |= bit,
                (7, 1) => add_twice(&mut regions.background[1], 0, 2, 4),
                (7, 2) => add(&mut regions.background_palettes[1], 0, 2),
                (8, 1) => {
                    add_twice(&mut regions.background[1], 2, 2, 4);
                }
                (8, 2) => add(&mut regions.sprites[1], 0, 8),
                (8, 3) => regions.sprite_palettes[1] |= bit,
                _ => {}
            }
        }
        self.regions = regions;
        self.arrange_views();
    }

    fn arrange_views(&mut self) {
        let mut overlaps = Vec::new();
        let mut view = |banks: u16, block: usize| {
            let address = (block << BLOCK_BITS) as u32;
            let place = match banks.count_ones() {
                0 => EMPTY,
                1 => Self::place(banks.trailing_zeros() as usize, address),
                _ => {
                    let copy = MERGED + (overlaps.len() << BLOCK_BITS);
                    overlaps.push((banks, address, copy));
                    copy
                }
            };
            place as u32
        };
        let regions = &self.regions;
        for unit in 0..2 {
            // The second unit has only 128 KiB of each kind.
            let few = if unit == 0 { 32 } else { 8 };
            let mut background = [0; 32];
            for (i, place) in background[..few].iter_mut().enumerate() {
                *place = view(regions.background[unit][i], i);
            }
            let few_sprites = few.min(16);
            let mut sprites = [0; 16];
            for (i, place) in sprites[..few_sprites].iter_mut().enumerate() {
                *place = view(regions.sprites[unit][i], i);
            }
            self.views.background[unit] = std::array::from_fn(|i| background[i % few]);
            self.views.sprites[unit] = std::array::from_fn(|i| sprites[i % few_sprites]);
            let palettes = &regions.background_palettes[unit];
            self.views.background_palettes[unit] = [0, 1].map(|i| view(palettes[i], i));
            self.views.sprite_palettes[unit] = view(regions.sprite_palettes[unit], 0);
        }
        self.overlaps = overlaps;
    }

    /// Brings the copies of blocks with several banks up to date.
    pub fn merge_overlaps(&self, memory: &mut Memory) {
        for &(banks, address, copy) in &self.overlaps {
            for offset in (0..1 << BLOCK_BITS).step_by(2) {
                let value = read_banks(memory, banks, address + offset as u32);
                memory.set(copy + offset, value.to_le_bytes());
            }
        }
    }

    /// The banks a processor finds at an address from 0x06000000 on.
    pub fn banks_at(&self, side: usize, address: u32) -> u16 {
        let block = (address >> 14) as usize;
        let regions = &self.regions;
        if side != 0 {
            return regions.arm7[block & 15];
        }
        match address >> 21 & 7 {
            0 => regions.background[0][block & 31],
            1 => regions.background[1][block & 7],
            2 => regions.sprites[0][block & 15],
            3 => regions.sprites[1][block & 7],
            _ => {
                let at = address as usize & 0xF_FFFF;
                let bank = PLACES.iter().rposition(|&place| place <= at).unwrap_or(0);
                if at < VRAM_SIZE {
                    regions.plain & 1 << bank
                } else {
                    0
                }
            }
        }
    }
}

/// Reads through banks that may lie on top of each other: their contents are combined.
pub fn read_banks(memory: &Memory, mut banks: u16, address: u32) -> u16 {
    let mut value = 0;
    while banks != 0 {
        value |= memory.half(Vram::place(banks.trailing_zeros() as usize, address));
        banks &= banks - 1;
    }
    value
}

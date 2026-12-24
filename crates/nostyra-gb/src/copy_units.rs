//! The two units that copy memory by themselves: sprites (OAM DMA), and blocks to video
//! memory on the Color (HDMA).

use nostyra_core_kit::state_fields;

use crate::bus::Bus;
use crate::ppu_timing::NEVER;

const SPRITE_BYTES: u64 = 160;
const BLOCK: u16 = 16;
/// Clocks the processor waits per block, whatever its speed.
const BLOCK_CLOCKS: u64 = 32;

#[derive(Default)]
pub struct SpriteCopy {
    /// Upper half of the source address, as last written.
    pub source: u8,
    from: u64,
    until: u64,
}

state_fields!(SpriteCopy: source, from, until);

impl SpriteCopy {
    /// The sprite memory is taken.
    pub fn is_busy(&self, clock: u64) -> bool {
        (self.from..self.until).contains(&clock)
    }
}

pub struct BlockCopy {
    pub source: u16,
    pub target: u16,
    /// Blocks to go, less one, as the register shows it.
    left: u8,
    active: bool,
    /// Time of the next block.
    pub next: u64,
}

state_fields!(BlockCopy: source, target, left, active, next);

impl Default for BlockCopy {
    fn default() -> Self {
        Self {
            source: 0,
            target: 0,
            left: 0x7F,
            active: false,
            next: NEVER,
        }
    }
}

pub enum CopyMode {
    Now,
    EveryHblank,
    Stopped,
}

impl BlockCopy {
    pub fn status(&self) -> u8 {
        self.left | u8::from(!self.active) << 7
    }

    pub fn start(&mut self, value: u8) -> CopyMode {
        if self.active && value & 0x80 == 0 {
            self.active = false;
            self.next = NEVER;
            return CopyMode::Stopped;
        }
        self.left = value & 0x7F;
        self.active = value & 0x80 != 0;
        if self.active {
            CopyMode::EveryHblank
        } else {
            CopyMode::Now
        }
    }
}

impl Bus {
    pub fn copy_sprites(&mut self, source: u8, clock: u64) {
        // A copy that is running goes on until the new one begins.
        let begins = clock + self.cycle;
        let copy = &mut self.sprite_copy;
        if !copy.is_busy(clock) {
            copy.from = begins + self.cycle;
        }
        copy.source = source;
        copy.until = begins + (SPRITE_BYTES + 1) * self.cycle;
        // The copier sees work RAM where the processor sees the registers.
        let page = if source >= 0xE0 {
            source - 0x20
        } else {
            source
        };
        let start = u16::from(page) << 8;
        let mut sprites = [0; SPRITE_BYTES as usize];
        for (address, sprite) in (start..).zip(&mut sprites) {
            *sprite = self.read(address, clock);
        }
        self.ppu.store_oam(&sprites, clock);
    }

    fn copy_block(&mut self, clock: u64) {
        for _ in 0..BLOCK {
            let source = self.block_copy.source;
            let value = match source {
                0x8000..=0x9FFF | 0xE000.. => 0xFF,
                _ => self.read(source, clock),
            };
            self.ppu
                .store_vram(0x8000 | self.block_copy.target & 0x1FFF, value, clock);
            self.block_copy.source = source.wrapping_add(1);
            self.block_copy.target = self.block_copy.target.wrapping_add(1);
        }
        let left = self.block_copy.left;
        if left == 0 {
            self.block_copy.active = false;
        }
        self.block_copy.left = left.wrapping_sub(1) & 0x7F;
    }

    /// Copies everything while the processor waits; returns when it goes on.
    pub fn copy_now(&mut self, mut clock: u64) -> u64 {
        for _ in 0..=self.block_copy.left {
            self.copy_block(clock);
            clock += BLOCK_CLOCKS;
        }
        self.block_copy.left = 0x7F;
        clock
    }

    pub fn schedule_block_copy(&mut self, clock: u64) {
        self.block_copy.next = if !self.block_copy.active {
            NEVER
        } else if !self.ppu.is_on() || self.ppu.is_hblank(clock) {
            clock
        } else {
            self.ppu.next_hblank(clock)
        };
    }

    /// One block in the pause between two lines.
    pub fn copy_in_hblank(&mut self) {
        let clock = self.clock;
        // The unit stands still while the processor sleeps.
        if !self.halted {
            self.copy_block(clock);
            self.clock += BLOCK_CLOCKS;
        }
        self.block_copy.next = if self.block_copy.active {
            self.ppu.hblank_after(clock)
        } else {
            NEVER
        };
    }
}

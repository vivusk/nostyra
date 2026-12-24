//! The two units that copy memory by themselves: sprites (OAM DMA), and blocks to video
//! memory on the Color (HDMA).

use nostyra_core_kit::state_fields;

use crate::bus::Bus;
use crate::ppu::Ppu;
use crate::ppu_timing::{COPY_DELAY, NEVER};

const SPRITE_BYTES: u64 = 160;
const BLOCK: u16 = 16;
/// Clocks the processor waits per block, whatever its speed.
const BLOCK_CLOCKS: u64 = 32;
/// The start of a copy between lines takes a little, too.
const OVERHEAD: u64 = 4;

pub struct SpriteCopy {
    /// Upper half of the source address, as last written.
    pub source: u8,
    from: u64,
    until: u64,
    /// Time the bytes are due: all at once, since nobody can look until the end.
    pub next: u64,
}

state_fields!(SpriteCopy: source, from, until, next);

impl Default for SpriteCopy {
    fn default() -> Self {
        Self {
            source: 0,
            from: 0,
            until: 0,
            next: NEVER,
        }
    }
}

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
    /// A block came due while the processor slept.
    waiting: bool,
    /// Time of the next block.
    pub next: u64,
}

state_fields!(BlockCopy: source, target, left, active, waiting, next);

impl Default for BlockCopy {
    fn default() -> Self {
        Self {
            source: 0,
            target: 0,
            left: 0x7F,
            active: false,
            waiting: false,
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
        // Also when it stops a copy: the blocks that were to go are forgotten.
        self.left = value & 0x7F;
        if self.active && value & 0x80 == 0 {
            self.active = false;
            self.next = NEVER;
            return CopyMode::Stopped;
        }
        self.active = value & 0x80 != 0;
        if self.active {
            CopyMode::EveryHblank
        } else {
            CopyMode::Now
        }
    }
}

impl Bus {
    pub fn start_sprite_copy(&mut self, source: u8, clock: u64) {
        let copy = &mut self.sprite_copy;
        // The sprite memory stays free for one more machine cycle, unless a copy is
        // running: that one goes on until the new one begins.
        copy.next = clock + self.cycle + 1;
        if !copy.is_busy(clock) {
            copy.from = copy.next;
        }
        copy.source = source;
        copy.until = clock + (SPRITE_BYTES + 2) * self.cycle;
    }

    pub fn copy_sprites(&mut self) {
        let clock = self.clock;
        let source = self.sprite_copy.source;
        self.sprite_copy.next = NEVER;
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
        self.change_picture(clock, |ppu| ppu.store_oam(&sprites, clock));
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
        clock + 2 * self.cycle
    }

    pub fn schedule_block_copy(&mut self, clock: u64) {
        self.block_copy.next = if self.ppu.is_pausing(clock) {
            clock
        } else {
            self.ppu.next_hblank(clock)
        };
    }

    /// Changes something in the picture chip. The next pause may then come at another time,
    /// or begin right now, as it does when the LCD goes off.
    pub fn change_picture(&mut self, clock: u64, change: impl FnOnce(&mut Ppu)) {
        if !self.block_copy.active {
            return change(&mut self.ppu);
        }
        let paused = self.ppu.is_pausing(clock);
        // The block of this very pause may still be due.
        let is_due = paused && self.block_copy.next <= clock + COPY_DELAY;
        change(&mut self.ppu);
        if !is_due {
            self.block_copy.next = if !paused && self.ppu.is_pausing(clock) {
                clock
            } else {
                self.ppu.next_hblank(clock)
            };
        }
    }

    /// One block in the pause between two lines.
    pub fn copy_in_hblank(&mut self) {
        let clock = self.clock;
        self.block_copy.next = NEVER;
        // The unit stands still while the processor sleeps, and catches up on one block.
        self.block_copy.waiting = self.halted;
        if !self.halted {
            self.copy_block(clock);
            self.clock += BLOCK_CLOCKS + OVERHEAD;
            if self.block_copy.active {
                self.block_copy.next = self.ppu.next_hblank(clock);
            }
        }
    }

    pub fn wake_block_copy(&mut self) {
        if std::mem::take(&mut self.block_copy.waiting) && self.block_copy.active {
            self.copy_in_hblank();
            self.reschedule();
        }
    }
}

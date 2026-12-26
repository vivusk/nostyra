//! The chip between processor, graphics, drive and controllers: interrupts and transfers.

use nostyra_core_kit::state_fields;

use crate::bus::{Bus, Event};
use crate::maple::Moment;
use crate::memory::Memory;

/// Numbers of the usual interrupts.
pub mod normal {
    pub const DRAWN_VIDEO: u32 = 0;
    pub const DRAWN_ISP: u32 = 1;
    pub const DRAWN_TSP: u32 = 2;
    pub const PICTURE_ENDS: u32 = 3;
    pub const PICTURE_BEGINS: u32 = 4;
    pub const LINE: u32 = 5;
    pub const YUV_DONE: u32 = 6;
    pub const LIST_OPAQUE: u32 = 7;
    pub const LIST_PUNCH_THROUGH: u32 = 21;
    pub const PVR_DMA: u32 = 11;
    pub const MAPLE_DONE: u32 = 12;
    pub const DRIVE_DMA: u32 = 14;
    pub const SOUND_DMA: u32 = 15;
    pub const CHANNEL_2: u32 = 19;
}

const REGISTERS: usize = 0x1800 / 4;

pub struct Asic {
    pub registers: [u32; REGISTERS],
    pub normal: u32,
    /// These stay as long as their reason does: the drive, the sound chip.
    pub external: u32,
    pub errors: u32,
}
state_fields!(Asic: registers, normal, external, errors);

// Offsets from 0x005F6800.
const C2D_ADDRESS: u32 = 0x000;
const C2D_LENGTH: u32 = 0x004;
const C2D_START: u32 = 0x008;
const RESET: u32 = 0x090;
const VERSION: u32 = 0x09C;
const NORMAL: u32 = 0x100;
const EXTERNAL: u32 = 0x104;
const ERRORS: u32 = 0x108;
/// Masks for level 2, 4 and 6: three registers each.
const MASKS: u32 = 0x110;
const MAPLE_TABLE: u32 = 0x404;
const MAPLE_TRIGGER: u32 = 0x410;
const MAPLE_ENABLE: u32 = 0x414;
const MAPLE_START: u32 = 0x418;
const DRIVE_FIRST: u32 = 0x800;
const DRIVE_LAST: u32 = 0x8FF;
const SOUND_DMA: u32 = 0x1000;

impl Asic {
    /// Reading registers of the disc drive changes something.
    pub fn is_drive(place: u32) -> bool {
        (DRIVE_FIRST..=DRIVE_LAST).contains(&(place - 0x005F_6800))
    }

    pub fn new() -> Self {
        Self {
            registers: [0; REGISTERS],
            normal: 0,
            external: 0,
            errors: 0,
        }
    }

    pub fn register(&self, offset: u32) -> u32 {
        self.registers[offset as usize / 4 % REGISTERS]
    }

    pub fn set(&mut self, offset: u32, value: u32) {
        self.registers[offset as usize / 4 % REGISTERS] = value;
    }

    pub fn happen(&mut self, which: u32) {
        self.normal |= 1 << which;
    }

    /// Priority and code of the interrupt it asks for.
    pub fn level(&self) -> Option<(u32, u32)> {
        // 2, 4 and 6 are the names of the pins; the last one is the most important.
        [(6, 0x320, 2), (4, 0x360, 1), (2, 0x3A0, 0)]
            .into_iter()
            .find(|&(_, _, pin)| {
                let mask = |i: u32| self.register(MASKS + pin * 0x10 + i * 4);
                self.normal & mask(0) | self.external & mask(1) | self.errors & mask(2) != 0
            })
            .map(|(level, code, _)| (level, code))
    }
}

impl Bus {
    pub fn read_system(&mut self, place: u32) -> u32 {
        let offset = place - 0x005F_6800;
        match offset {
            NORMAL => {
                let more = u32::from(self.asic.external != 0) << 30
                    | u32::from(self.asic.errors != 0) << 31;
                self.asic.normal | more
            }
            EXTERNAL => self.asic.external,
            ERRORS => self.asic.errors,
            VERSION => 0x0B,
            // Nothing waits in any FIFO.
            0x08C => 0,
            C2D_START => u32::from(self.due[Event::PvrDma as usize] != u64::MAX),
            MAPLE_START => u32::from(self.due[Event::MapleDone as usize] != u64::MAX),
            DRIVE_FIRST..=DRIVE_LAST => self.read_drive(offset - DRIVE_FIRST),
            _ => self.asic.register(offset),
        }
    }

    pub fn write_system(&mut self, mut memory: Memory<'_>, place: u32, value: u32) {
        let offset = place - 0x005F_6800;
        match offset {
            NORMAL => self.asic.normal &= !value,
            EXTERNAL => {}
            ERRORS => self.asic.errors &= !value,
            RESET => self
                .messages
                .note(|| format!("reset asked for: {value:08X}")),
            C2D_START => {
                if value & 1 != 0 {
                    self.start_pvr_dma(&memory);
                }
            }
            MAPLE_START => {
                if value & 1 != 0 && self.asic.register(MAPLE_ENABLE) & 1 != 0 {
                    self.start_maple(&mut memory);
                }
            }
            DRIVE_FIRST..=DRIVE_LAST => self.write_drive(memory, offset - DRIVE_FIRST, value),
            _ => {
                self.asic.set(offset, value);
                match offset {
                    MASKS..=0x138 => self.look_now(),
                    SOUND_DMA..=0x107F => self.write_sound_dma(memory, offset - SOUND_DMA),
                    0x1418 if value & 1 != 0 => self.copy_to_vram(&mut memory),
                    _ => {}
                }
            }
        }
    }

    /// Channel 2 of the SH-4 sends a block to the graphics chip.
    fn start_pvr_dma(&mut self, memory: &Memory<'_>) {
        let target = self.asic.register(C2D_ADDRESS) & 0x03FF_FFE0 | 0x1000_0000;
        let length = match self.asic.register(C2D_LENGTH) & 0x00FF_FFE0 {
            0 => 0x0100_0000,
            length => length,
        };
        let source = self.onchip.dma[2].source;
        let mut block = [0; 32];
        for offset in (0..length).step_by(32) {
            memory.read(source.wrapping_add(offset), &mut block);
            self.send_block(target, offset, &block);
        }
        self.onchip.finish_dma(2, length);
        self.asic.set(C2D_LENGTH, 0);
        // About 32 bytes in 5 cycles of 100 MHz.
        self.schedule(Event::PvrDma, self.now + u64::from(length / 32) * 20 + 64);
        self.watch_lists();
    }

    pub fn finish_pvr_dma(&mut self) {
        self.interrupt(normal::CHANNEL_2);
    }

    /// 32 bytes for one of the ways into the graphics chip.
    fn send_block(&mut self, target: u32, offset: u32, block: &[u8; 32]) {
        if target & 0x0180_0000 == 0 {
            let words = std::array::from_fn(|i| {
                u32::from_le_bytes(std::array::from_fn(|k| block[i * 4 + k]))
            });
            self.pvr.tiles.push(words);
        } else if target & 0x0100_0000 == 0 {
            self.pvr.take_yuv(block);
        } else {
            let place = target.wrapping_add(offset) & 0x00FF_FFFF;
            let is_narrow = self.asic.register(0x084) & 1 != 0;
            let place = place & 0x007F_FFFF | u32::from(is_narrow) << 24;
            self.settle_pictures(place, 32);
            self.pvr.vram.write_block(place, block);
        }
    }

    /// The program sends one of its two store queues.
    pub fn send_queue(&mut self, mut memory: Memory<'_>, queues: &[u32; 16], address: u32) {
        let number = address >> 5 & 1;
        let words: [u32; 8] = std::array::from_fn(|i| queues[number as usize * 8 + i]);
        let upper = self.onchip.queue_address[number as usize] << 24 & 0x1C00_0000;
        let target = upper | address & 0x03FF_FFE0;
        if upper == 0x1000_0000 && target & 0x0180_0000 == 0 {
            self.pvr.tiles.push(words);
            self.watch_lists();
            return;
        }
        let mut block = [0; 32];
        for (bytes, word) in block.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *bytes = word.to_le_bytes();
        }
        match upper >> 26 {
            4 => self.send_block(target, 0, &block),
            3 => {
                let has_changed = memory.write(target, &block);
                self.code_changed(has_changed);
            }
            1 => {
                self.settle_pictures(target, 32);
                self.pvr.vram.write_block(target, &block);
            }
            _ => {
                for (i, word) in words.into_iter().enumerate() {
                    self.write(memory.again(), target + i as u32 * 4, 4, word);
                }
            }
        }
    }

    /// Transfers between main and video memory that the graphics chip starts itself.
    fn copy_to_vram(&mut self, memory: &mut Memory<'_>) {
        let [video, main, length, reads] =
            [0x1400, 0x1404, 0x1408, 0x140C].map(|offset| self.asic.register(offset));
        let mut block = [0; 32];
        self.settle_pictures(video & 0x1FFF_FFFF, length & 0x00FF_FFE0);
        for offset in (0..length & 0x00FF_FFE0).step_by(32) {
            let (video, main) = (video.wrapping_add(offset), main.wrapping_add(offset));
            if reads & 1 == 0 {
                memory.read(main, &mut block);
                self.pvr.vram.write_block(video, &block);
            } else {
                self.pvr.vram.read_block(video, &mut block);
                let has_changed = memory.write(main, &block);
                self.code_changed(has_changed);
            }
        }
        self.asic.set(0x1418, 0);
        self.interrupt(normal::PVR_DMA);
    }

    fn start_maple(&mut self, memory: &mut Memory<'_>) {
        let table = self.asic.register(MAPLE_TABLE);
        let now = Moment {
            clock: self.now,
            calendar: self.aica.seconds(self.now),
        };
        let (has_changed, bytes) = self.maple.transfer(memory, table, now);
        self.code_changed(has_changed);
        // 2 Mbit a second.
        let time = 40_000 + u64::from(bytes) * 1600;
        self.schedule(Event::MapleDone, self.now + time);
    }

    pub fn finish_maple(&mut self) {
        self.interrupt(normal::MAPLE_DONE);
    }

    /// Controllers can also be asked at the end of every picture.
    pub fn maple_at_picture_end(&mut self, memory: &mut Memory<'_>) {
        if self.asic.register(MAPLE_TRIGGER) & 1 != 0 && self.asic.register(MAPLE_ENABLE) & 1 != 0 {
            self.start_maple(memory);
        }
    }
}

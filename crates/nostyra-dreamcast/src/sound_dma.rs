//! Transfers between main memory and the sound chip that need no processor.

use crate::asic::normal;
use crate::bus::{Bus, Event};
use crate::memory::Memory;

// Offsets from 0x005F7800, as in `Bus::write_sound_dma`.
const SOUND_ADDRESS: u32 = 0x1000;
const MAIN_ADDRESS: u32 = 0x1004;
const LENGTH: u32 = 0x1008;
const DIRECTION: u32 = 0x100C;
const ENABLE: u32 = 0x1014;
const START: u32 = 0x18;

impl Bus {
    pub fn write_sound_dma(&mut self, mut memory: Memory<'_>, offset: u32) {
        let is_start = offset == START && self.asic.register(0x1000 + START) & 1 != 0;
        if !is_start || self.asic.register(ENABLE) & 1 == 0 {
            return;
        }
        let [sound, main, length, direction] = [SOUND_ADDRESS, MAIN_ADDRESS, LENGTH, DIRECTION]
            .map(|offset| {
                self.asic.register(offset) & 0x9FFF_FFE0 | self.asic.register(offset) & 1
            });
        let size = length & 0x00FF_FFE0;
        self.aica.catch_up(self.now);
        for at in (0..size).step_by(4) {
            let (sound, main) = (sound.wrapping_add(at) & !1, main.wrapping_add(at) & !1);
            let place = sound & 0x01FF_FFFF;
            // On its bus there are only the sound chip and its memory. Other addresses go
            // nowhere, least of all to the registers that start this.
            if !(0x0070_0000..0x0100_0000).contains(&place) {
                self.unknown("sound DMA", sound & !0xFFFF, 4);
                continue;
            }
            if direction & 1 == 0 {
                let word = memory.read32(main);
                self.write(memory.again(), place, 4, word);
            } else {
                let word = self.read(memory.again(), place, 4);
                let has_changed = memory.write32(main, word);
                self.code_changed(has_changed);
            }
        }
        // About 11 MB a second.
        self.schedule(Event::SoundDma, self.now + u64::from(size) * 36 + 64);
    }

    pub fn finish_sound_dma(&mut self) {
        self.asic.set(0x1000 + START, 0);
        if self.asic.register(LENGTH) >> 31 != 0 {
            self.asic.set(ENABLE, 0);
        }
        self.interrupt(normal::SOUND_DMA);
    }
}

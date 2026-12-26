//! Registers of both processors, 32 bits at a time.

use crate::console::{Console, ARM7, ARM9};
use crate::interrupts::line;
use crate::vram::BANKS;

/// Replaces the bits in `mask`.
fn put(target: &mut u32, value: u32, mask: u32) {
    *target = *target & !mask | value & mask;
}

fn put_half(target: &mut u16, value: u32, mask: u32) {
    *target = *target & !(mask as u16) | value as u16 & mask as u16;
}

impl Console {
    /// `address` is a multiple of 4.
    pub(crate) fn read_io(&mut self, side: usize, address: u32, now: u64) -> u32 {
        let offset = address & 0xFF_FFFF;
        match offset {
            0x004 => self.video.read_status(side, now),
            0x0B0..=0x0EF => self.read_dma(side, offset - 0xB0),
            0x100..=0x10F => self.timers[side].read((offset - 0x100) as usize / 4, now),
            0x130 => u32::from(self.keys[0]) | u32::from(self.key_interrupt[side]) << 16,
            0x134 if side == ARM7 => 0x8000 | u32::from(self.keys[1]) << 16,
            0x138 if side == ARM7 => self.rtc.read().into(),
            0x1A0..=0x1AF => self.read_card(side, offset, now),
            0x1C0 if side == ARM7 => self.spi.read(),
            0x180 => self.ipc.read_sync(side),
            0x184 => self.ipc.read_control(side),
            0x204 => self.read_external_memory(side),
            0x208 => self.cores[side].interrupts.master.into(),
            0x210 => self.cores[side].interrupts.enabled,
            0x214 => self.cores[side].interrupts.requests,
            0x300 => self.kept.post[side].into(),
            0x10_0000 => self.receive_ipc(side),
            0x10_0010 => self.take_card_word(side, now),
            _ if side == ARM9 => self.read_io9(offset, now),
            0x304 => self.kept.power7,
            0x400..=0x51F => {
                self.catch_up_sound(now);
                self.sound.read(offset)
            }
            0x240 => {
                let banks = [2, 3].map(|bank| u32::from(self.vram.control[bank] & 0x87 == 0x82));
                banks[0] | banks[1] << 1 | u32::from(self.memory.map.shared) << 8
            }
            _ => 0,
        }
    }

    /// The ARM9 decides who gets the slots; the ARM7 sees that.
    fn read_external_memory(&self, side: usize) -> u32 {
        let [nine, seven] = self.kept.external_memory;
        let value = if side == ARM9 {
            nine
        } else {
            nine & 0xFF80 | seven & 0x7F
        };
        u32::from(value) | 0x2000
    }

    fn read_io9(&mut self, offset: u32, now: u64) -> u32 {
        match offset {
            0x060 => self.raster.registers.control,
            0x000..=0x06F => self.screens[0].read(offset as usize),
            0x1000..=0x106F => self.screens[1].read(offset as usize & 0xFF),
            0x244 => u32::from(self.memory.map.shared) << 24,
            0x280..=0x2BF => self.math.read(offset, now),
            0x304 => self.kept.power,
            0x600..=0x6A3 => {
                self.gx.catch_up(now);
                self.gx.read(offset)
            }
            _ => 0,
        }
    }

    /// `value` lies where it belongs in the word; only the bits in `mask` are written.
    pub(crate) fn write_io(&mut self, side: usize, address: u32, value: u32, mask: u32, now: u64) {
        let offset = address & 0xFF_FFFF;
        match offset {
            0x400..=0x5FF if side == ARM9 => self.write_gx(offset, value, now),
            0x004 => self.video.write_status(side, value, mask),
            0x0B0..=0x0EF => self.write_dma(side, offset - 0xB0, value, mask, now),
            0x100..=0x10F => {
                let interrupts = self.timers[side].overflow(now);
                self.request(side, interrupts);
                self.timers[side].write((offset - 0x100) as usize / 4, value, mask, now);
                self.expect(side, self.timers[side].due);
            }
            0x130 => {
                put_half(&mut self.key_interrupt[side], value >> 16, mask >> 16);
                self.look_at_keys(side);
            }
            0x138 if side == ARM7 => {
                let lines = u32::from(self.rtc.read());
                self.rtc.write((lines & !mask | value & mask) as u16, now);
            }
            0x1A0..=0x1AF => self.write_card(side, offset, value, mask, now),
            0x1C0 if side == ARM7 => self.write_spi(value, mask, now),
            0x180 => {
                let old = u32::from(self.ipc.sync[side]);
                self.write_ipc_sync(side, old & !mask | value & mask);
            }
            0x184 => {
                let old = self.ipc.read_control(side) & !(1 << 14);
                self.write_ipc_control(side, old & !mask | value & mask);
            }
            0x188 => self.send_ipc(side, value),
            0x204 => put_half(&mut self.kept.external_memory[side], value, mask),
            0x208 => {
                if mask & 1 != 0 {
                    self.cores[side].interrupts.master = value & 1 != 0;
                    self.look_at_interrupts(side);
                }
            }
            0x210 => {
                put(&mut self.cores[side].interrupts.enabled, value, mask);
                self.look_at_interrupts(side);
            }
            0x214 => {
                self.cores[side].interrupts.requests &= !(value & mask);
                if side == ARM9 && self.gx.wants_interrupt() {
                    self.request(side, line::GEOMETRY);
                }
            }
            0x300 => {
                self.kept.post[side] |= (value & mask) as u8 & 1;
                // HALTCNT
                if side == ARM7 && mask >> 8 & 0xFF != 0 {
                    self.power_down(value >> 14 & 3);
                }
            }
            _ if side == ARM9 => self.write_io9(offset, value, mask, now),
            0x304 => put(&mut self.kept.power7, value, mask),
            0x400..=0x51F => {
                self.catch_up_sound(now);
                self.sound.write(offset, value, mask, now);
            }
            _ => {}
        }
    }

    /// KEYCNT: an interrupt for one of some keys, or for all of them together.
    pub(crate) fn look_at_keys(&mut self, side: usize) {
        let control = self.key_interrupt[side];
        let wanted = control & 0x3FF;
        let pressed = !self.keys[0] & wanted;
        let happens = if control >> 15 != 0 {
            wanted != 0 && pressed == wanted
        } else {
            pressed != 0
        };
        if control >> 14 & 1 != 0 && happens {
            self.request(side, line::KEYS);
        }
    }

    fn write_io9(&mut self, offset: u32, value: u32, mask: u32, now: u64) {
        match offset {
            0x060 | 0x330..=0x3BF => self.raster.registers.write(offset, value, mask),
            0x068 => self.fifo.push(value),
            0x000..=0x06F => {
                self.screens[0].write(offset as usize, value, mask);
                if offset == 0x064 {
                    self.capture_changes(now);
                }
            }
            0x1000..=0x106F => self.screens[1].write(offset as usize & 0xFF, value, mask),
            0x240 | 0x244 | 0x248 => {
                for i in 0..4 {
                    if mask >> (8 * i) & 0xFF == 0 {
                        continue;
                    }
                    let value = (value >> (8 * i)) as u8;
                    match offset - 0x240 + i {
                        7 => self.share_memory(value & 3),
                        at @ 0..=6 => self.map_bank(at as usize, value),
                        at @ 8..=9 => self.map_bank(at as usize - 1, value),
                        _ => {}
                    }
                }
            }
            0x280..=0x2BF => self.math.write(offset, value, mask, now),
            0x304 => put(&mut self.kept.power, value, mask),
            0x600 => {
                self.gx.catch_up(now);
                self.gx.write_status(value, mask);
                self.attend_gx_soon(ARM9, now);
            }
            0x610 => self.gx.set_dot_depth(value),
            _ => {}
        }
    }

    fn share_memory(&mut self, value: u8) {
        if self.memory.map.shared != value {
            self.memory.map.shared = value;
            self.memory.map_shared();
            self.memory_moved();
        }
    }

    fn map_bank(&mut self, bank: usize, value: u8) {
        let bank = bank % BANKS;
        if self.vram.control[bank] == value {
            return;
        }
        self.vram.control[bank] = value;
        self.vram.arrange();
        self.memory.map_vram(&self.vram);
        self.memory_moved();
    }

    /// The programs themselves may lie elsewhere now.
    fn memory_moved(&mut self) {
        for side in [ARM9, ARM7] {
            self.end_turn(side);
            self.cores[side].code.forget_all_elsewhere();
            self.cores[side].code.leave_page();
        }
    }
}

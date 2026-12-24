//! CPU access to the picture unit ($2100-$213F).

use crate::ppu::Ppu;
use crate::ppu_reuse::BLOCK_SHIFT;

const PPU1_VERSION: u8 = 1;
const PPU2_VERSION: u8 = 3;

impl Ppu {
    pub fn write(&mut self, register: u8, value: u8) {
        // All but the data ports can change how a line looks.
        self.drawn.settings_stale |= !matches!(register, 0x04 | 0x15..=0x19 | 0x21 | 0x22);
        match register {
            0x00 => {
                if self.blank && value & 0x80 == 0 && self.in_vblank {
                    self.oam_address = self.oam_reload << 1;
                }
                self.blank = value & 0x80 != 0;
                self.brightness = value & 0xF;
            }
            0x01 => {
                self.obj_select = value;
                self.sprite_rows.stale = true;
            }
            0x02 => {
                self.oam_reload = self.oam_reload & 0x100 | u16::from(value);
                self.oam_address = self.oam_reload << 1;
            }
            0x03 => {
                self.oam_reload = self.oam_reload & 0xFF | u16::from(value & 1) << 8;
                self.oam_rotate = value & 0x80 != 0;
                self.oam_address = self.oam_reload << 1;
            }
            0x04 => self.write_oam(value),
            0x05 => {
                self.mode = value & 7;
                self.bg3_on_top = value & 8 != 0;
                for (index, bg) in self.backgrounds.iter_mut().enumerate() {
                    bg.big_tiles = value >> (4 + index) & 1 != 0;
                }
            }
            0x06 => {
                self.mosaic_size = (value >> 4) + 1;
                for (index, bg) in self.backgrounds.iter_mut().enumerate() {
                    bg.mosaic = value >> index & 1 != 0;
                }
            }
            0x07..=0x0A => {
                let bg = &mut self.backgrounds[usize::from(register - 7)];
                bg.map_base = u16::from(value & 0x7C) << 9;
                bg.map_size = value & 3;
            }
            0x0B | 0x0C => {
                let first = usize::from(register - 0x0B) * 2;
                self.backgrounds[first].tile_base = u16::from(value & 7) << 13;
                self.backgrounds[first + 1].tile_base = u16::from(value >> 4 & 7) << 13;
            }
            0x0D..=0x14 => self.write_scroll(register - 0x0D, value),
            0x15 => self.vram_step = value,
            0x16 => {
                self.vram_address = self.vram_address & 0xFF00 | u16::from(value);
                self.vram_latch = self.read_vram_word();
            }
            0x17 => {
                self.vram_address = self.vram_address & 0xFF | u16::from(value) << 8;
                self.vram_latch = self.read_vram_word();
            }
            0x18 | 0x19 => self.write_vram(register & 1, value),
            0x1A => self.mode7.settings = value,
            0x1B..=0x20 => self.write_mode7(register, value),
            0x21 => self.palette_address = u16::from(value) << 1,
            0x22 => self.write_palette(value),
            0x23..=0x25 => {
                let first = usize::from(register - 0x23) * 2;
                self.windows[first].enable = value & 0xF;
                self.windows[first + 1].enable = value >> 4;
            }
            0x26..=0x29 => self.window_edges[usize::from(register - 0x26)] = value,
            0x2A => {
                for (index, window) in self.windows[..4].iter_mut().enumerate() {
                    window.logic = value >> (index * 2) & 3;
                }
            }
            0x2B => {
                self.windows[4].logic = value & 3;
                self.windows[5].logic = value >> 2 & 3;
            }
            0x2C => self.main_layers = value & 0x1F,
            0x2D => self.sub_layers = value & 0x1F,
            0x2E => self.main_windowed = value & 0x1F,
            0x2F => self.sub_windowed = value & 0x1F,
            0x30 => self.math_control = value,
            0x31 => self.math_layers = value,
            0x32 => {
                for channel in 0..3 {
                    if value >> (5 + channel) & 1 != 0 {
                        let shift = channel * 5;
                        self.fixed_color =
                            self.fixed_color & !(0x1F << shift) | u16::from(value & 0x1F) << shift;
                    }
                }
            }
            0x33 => {
                self.display_settings = value;
                self.sprite_rows.stale = true;
            }
            _ => {}
        }
    }

    pub fn read(&mut self, register: u8, clock: i32) -> u8 {
        match register {
            0x34..=0x36 => {
                let product = i32::from(self.mode7.a) * i32::from(self.mode7.b >> 8);
                (product >> (u32::from(register - 0x34) * 8)) as u8
            }
            0x37 => {
                self.latch_counters(clock);
                0x21
            }
            0x38 => {
                let value = self.oam[oam_index(self.oam_address)];
                self.oam_address = (self.oam_address + 1) & 0x3FF;
                value
            }
            0x39 | 0x3A => {
                let value = (self.vram_latch >> (u16::from(register - 0x39) * 8)) as u8;
                if (register == 0x3A) == (self.vram_step & 0x80 != 0) {
                    self.vram_latch = self.read_vram_word();
                    self.step_vram_address();
                }
                value
            }
            0x3B => {
                let word = self.palette[usize::from(self.palette_address >> 1)];
                let value = (word >> ((self.palette_address & 1) * 8)) as u8;
                self.palette_address = (self.palette_address + 1) & 0x1FF;
                value
            }
            0x3C => Self::read_counter(self.h_counter, &mut self.counter_high[0]),
            0x3D => Self::read_counter(self.v_counter, &mut self.counter_high[1]),
            0x3E => self.sprite_overflow | PPU1_VERSION,
            0x3F => {
                let latched = std::mem::take(&mut self.counters_latched);
                self.counter_high = [false; 2];
                u8::from(self.odd_field) << 7
                    | u8::from(latched) << 6
                    | u8::from(self.pal) << 4
                    | PPU2_VERSION
            }
            _ => 0x21,
        }
    }

    fn read_counter(counter: u16, high: &mut bool) -> u8 {
        *high = !*high;
        if *high {
            counter as u8
        } else {
            (counter >> 8) as u8
        }
    }

    fn write_oam(&mut self, value: u8) {
        self.sprite_rows.stale = true;
        let address = self.oam_address;
        if address & 0x200 != 0 {
            self.oam[oam_index(address)] = value;
        } else if address & 1 == 0 {
            self.oam_latch = value;
        } else {
            // The low table takes whole words.
            self.oam[usize::from(address - 1)] = self.oam_latch;
            self.oam[usize::from(address)] = value;
        }
        self.oam_address = (address + 1) & 0x3FF;
    }

    /// Even registers are horizontal, odd ones vertical; both are written twice through a
    /// shared latch.
    fn write_scroll(&mut self, index: u8, value: u8) {
        let high = u16::from(value) << 8;
        let bg = &mut self.backgrounds[usize::from(index >> 1)];
        if index & 1 == 0 {
            let fine = u16::from(self.scroll_latch & !7 | self.scroll_latch_h & 7);
            bg.h_scroll = (high | fine) & 0x3FF;
            self.scroll_latch_h = value;
        } else {
            bg.v_scroll = (high | u16::from(self.scroll_latch)) & 0x3FF;
        }
        self.scroll_latch = value;
        if index < 2 {
            let word = (high | u16::from(self.mode7_latch)) & 0x1FFF;
            self.mode7_latch = value;
            if index == 0 {
                self.mode7.h_scroll = word;
            } else {
                self.mode7.v_scroll = word;
            }
        }
    }

    fn write_mode7(&mut self, register: u8, value: u8) {
        let word = u16::from(value) << 8 | u16::from(self.mode7_latch);
        self.mode7_latch = value;
        match register {
            0x1B => self.mode7.a = word as i16,
            0x1C => self.mode7.b = word as i16,
            0x1D => self.mode7.c = word as i16,
            0x1E => self.mode7.d = word as i16,
            0x1F => self.mode7.center_x = word & 0x1FFF,
            _ => self.mode7.center_y = word & 0x1FFF,
        }
    }

    fn write_palette(&mut self, value: u8) {
        if self.palette_address & 1 == 0 {
            self.palette_latch = value;
        } else {
            let word = u16::from(value & 0x7F) << 8 | u16::from(self.palette_latch);
            let index = usize::from(self.palette_address >> 1);
            if self.palette[index] != word {
                self.palette[index] = word;
                self.rgb.set(index, word);
                self.drawn.color_changed(index);
            }
        }
        self.palette_address = (self.palette_address + 1) & 0x1FF;
    }

    /// VRAM byte address after the optional tile-order address rotation.
    fn vram_index(&self) -> usize {
        let a = self.vram_address;
        let mapped = match self.vram_step >> 2 & 3 {
            0 => a,
            1 => a & 0xFF00 | a << 3 & 0xF8 | a >> 5 & 7,
            2 => a & 0xFE00 | a << 3 & 0x1F8 | a >> 6 & 7,
            _ => a & 0xFC00 | a << 3 & 0x3F8 | a >> 7 & 7,
        };
        usize::from(mapped & 0x7FFF) << 1
    }

    fn read_vram_word(&self) -> u16 {
        let at = self.vram_index();
        u16::from_le_bytes([self.vram[at], self.vram[at | 1]])
    }

    fn step_vram_address(&mut self) {
        let step = match self.vram_step & 3 {
            0 => 1,
            1 => 32,
            _ => 128,
        };
        self.vram_address = self.vram_address.wrapping_add(step);
    }

    /// Whether VRAM can be written and words follow each other: how tiles are uploaded.
    pub fn takes_words(&self) -> bool {
        self.vram_step == 0x80 && self.vram_open()
    }

    /// Writes one half of a word through the data port while `takes_words` holds.
    #[inline(always)]
    pub fn write_vram_word(&mut self, register: u8, value: u8) {
        let high = register & 1;
        let at = usize::from(self.vram_address & 0x7FFF) << 1 | usize::from(high);
        self.set_vram(at, value);
        self.vram_address = self.vram_address.wrapping_add(u16::from(high));
    }

    /// The same for many bytes, starting with the low or the high half.
    pub fn write_vram_bytes(&mut self, bytes: &[u8], high: bool) {
        let first = usize::from(self.vram_address & 0x7FFF) << 1 | usize::from(high);
        let (until_end, rest) = bytes.split_at(bytes.len().min(self.vram.len() - first));
        self.copy_to_vram(first, until_end);
        self.copy_to_vram(0, rest);
        let words = (usize::from(high) + bytes.len()) / 2;
        self.vram_address = self.vram_address.wrapping_add(words as u16);
    }

    /// Many games upload the same tiles again in every frame, so only real changes count.
    fn copy_to_vram(&mut self, mut at: usize, mut bytes: &[u8]) {
        const BLOCK: usize = 1 << BLOCK_SHIFT;
        while !bytes.is_empty() {
            let (part, rest) = bytes.split_at(bytes.len().min(BLOCK - at % BLOCK));
            let target = &mut self.vram[at..at + part.len()];
            if target != part {
                target.copy_from_slice(part);
                self.drawn.block_changed(at);
            }
            (at, bytes) = (at + part.len(), rest);
        }
    }

    #[inline(always)]
    fn set_vram(&mut self, at: usize, value: u8) {
        if self.vram[at] != value {
            self.vram[at] = value;
            self.drawn.block_changed(at);
        }
    }

    fn write_vram(&mut self, high: u8, value: u8) {
        if self.vram_open() {
            let at = self.vram_index() | usize::from(high);
            self.set_vram(at, value);
        }
        if (high != 0) == (self.vram_step & 0x80 != 0) {
            self.step_vram_address();
        }
    }
}

/// The 32-byte high table repeats through the upper half of the address space.
fn oam_index(address: u16) -> usize {
    if address & 0x200 != 0 {
        0x200 | usize::from(address & 0x1F)
    } else {
        usize::from(address)
    }
}

#[cfg(test)]
mod tests {
    use crate::ppu::Ppu;

    #[test]
    fn many_bytes_land_where_single_ones_do() {
        for (address, high, count) in [(0x1234, false, 7), (0x7FFE, true, 40), (0xFFFF, true, 1)] {
            let (mut fast, mut slow) = (Ppu::new(false), Ppu::new(false));
            for ppu in [&mut fast, &mut slow] {
                (ppu.vram_step, ppu.vram_address) = (0x80, address);
                assert!(ppu.takes_words());
            }
            let bytes: Vec<u8> = (1..=count).collect();
            fast.write_vram_bytes(&bytes, high);
            for (index, &byte) in bytes.iter().enumerate() {
                slow.write_vram((index as u8 + u8::from(high)) & 1, byte);
            }
            assert!(fast.vram == slow.vram, "from {address:04X}");
            assert_eq!(fast.vram_address, slow.vram_address);
        }
    }
}

//! The chip's small memory for the colours of textures with few of them.

use super::memory::{
    address, colour_table, format_of, Pages, BLOCKS, CT16, CT16S, CT32, T4, T4HH, T4HL, T8, T8H,
};
use super::registers::bits;
use super::Gs;

pub(super) const fn few_colours(format: u32) -> Option<u32> {
    match format {
        T8 | T8H => Some(256),
        T4 | T4HL | T4HH => Some(16),
        _ => None,
    }
}

impl Gs {
    /// A texture was chosen: its colours are loaded if it says so.
    pub(super) fn load_colours(&mut self, tex0: u64) {
        let base = bits(tex0, 37, 14);
        let loads = match bits(tex0, 61, 3) {
            1 => true,
            2 | 3 => {
                self.clut_bases[bits(tex0, 61, 1) as usize] = base;
                true
            }
            control @ (4 | 5) => {
                let kept = &mut self.clut_bases[control as usize & 1];
                let changed = *kept != base;
                *kept = base;
                changed
            }
            _ => false,
        };
        let Some(count) = few_colours(format_of(bits(tex0, 20, 6))).filter(|_| loads) else {
            return;
        };
        let format = bits(tex0, 51, 4);
        let first = bits(tex0, 56, 5) * 16;
        let in_rows = bits(tex0, 55, 1) != 0;
        let (row_width, row_x, row_y) = (
            bits(self.reg.texclut, 0, 6),
            bits(self.reg.texclut, 6, 6) * 16,
            bits(self.reg.texclut, 12, 10),
        );
        let table = colour_table(format);
        let place = |i: u32| {
            if in_rows {
                return address(CT16, base, row_width, row_x + i, row_y);
            }
            let place = table[i as usize & 255];
            let word = (base * 64 + place / 32) & (BLOCKS * 64 - 1);
            (word as usize, place % 32)
        };
        let mut pages = Pages::default();
        let mut seen = None;
        for i in 0..count {
            let block = place(i).0 as u32 / 64;
            if seen != Some(block) && self.is_stale(block) {
                pages.add(block / 32);
            }
            seen = Some(block);
        }
        if !pages.is_empty() {
            self.refresh(&pages);
        }
        let mut changed = false;
        for i in 0..count {
            let (word, shift) = place(i);
            let value = self.memory[word] >> shift;
            let mut put = |at: u32, value: u16| {
                let old = &mut self.clut[at as usize & 511];
                changed |= *old != value;
                *old = value;
            };
            put(first + i, value as u16);
            if format == CT32 && !in_rows {
                put(((first + i) & 255) + 256, (value >> 16) as u16);
            }
        }
        if changed {
            self.clut_version += 1;
        }
    }

    /// The colours for a texture as the shader wants them, with alpha made from TEXA.
    pub(super) fn colours(&self, tex0: u64, out: &mut Vec<u32>) {
        let count = few_colours(format_of(bits(tex0, 20, 6))).unwrap_or(0);
        let format = bits(tex0, 51, 4);
        let first = bits(tex0, 56, 5) * 16;
        for i in 0..count {
            let low = u32::from(self.clut[(first + i) as usize & 511]);
            out.push(if matches!(format, CT16 | CT16S) {
                self.expanded(low)
            } else {
                low | u32::from(self.clut[(((first + i) & 255) + 256) as usize]) << 16
            });
        }
    }

    fn expanded(&self, colour: u32) -> u32 {
        let texa = self.reg.texa;
        let alpha = if colour >> 15 & 1 != 0 {
            bits(texa, 32, 8)
        } else if bits(texa, 15, 1) != 0 && colour == 0 {
            0
        } else {
            bits(texa, 0, 8)
        };
        (colour & 31) << 3 | (colour >> 5 & 31) << 11 | (colour >> 10 & 31) << 19 | alpha << 24
    }
}

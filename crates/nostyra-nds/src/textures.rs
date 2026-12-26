//! Decoded textures. They stay until somebody writes to the video memory they came from.

use std::collections::HashMap;

use crate::memory::{Memory, MARK_BITS, SIZE, TEXTURE, VRAM, VRAM_SIZE};
use crate::vram::{read_banks, Vram};

/// Changes are noted by blocks of this many bytes.
const BLOCK_BITS: usize = 12;
const BLOCKS: usize = VRAM_SIZE >> BLOCK_BITS;
/// Decoded texels to keep at most before starting anew: 32 MiB.
const MOST_TEXELS: usize = 8 << 20;
/// Bits of TEXIMAGE_PARAM that say what the texels are.
const IMAGE: u32 = 0x3FF0_FFFF;
/// Where alpha begins in a decoded texel.
const ALPHA: u32 = 24;

/// Texture and palette slots, as banks.
type Layout = ([u16; 4], [u16; 6]);

#[derive(Clone, Default)]
struct Entry {
    first: usize,
    /// When it was decoded.
    decoded_at: u64,
    /// The picture for which it was last found to be up to date.
    checked_at: u64,
    /// Blocks of video memory it came from.
    blocks: Vec<u8>,
}

/// A decoded texture: 6 bits per colour from bits 0, 8 and 16 on, and 5 bits of alpha.
/// Invisible texels are 0.
#[derive(Clone, Copy)]
pub struct Texture {
    pub first: usize,
    pub width_bits: u32,
    pub height_bits: u32,
}

pub struct Textures {
    entries: HashMap<(u32, u32, u32), Entry>,
    layouts: Vec<Layout>,
    layout: u32,
    /// When something was last written to each block.
    written_at: [u64; BLOCKS],
    /// Counts writes and pictures.
    pub clock: u64,
}

impl Textures {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
            layouts: Vec::new(),
            layout: 0,
            written_at: [0; BLOCKS],
            clock: 1,
        }
    }

    /// After loading a state, when anything may be different.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.layouts.clear();
    }

    /// Somebody wrote to a place in memory that a texture came from.
    pub fn changed(&mut self, memory: &mut Memory, place: usize) {
        let block = place.saturating_sub(VRAM) >> BLOCK_BITS;
        self.clock += 1;
        self.written_at[block % BLOCKS] = self.clock;
        // Until somebody decodes it again nobody needs to know of further writes.
        let first = (place & (SIZE - 1)) >> BLOCK_BITS << (BLOCK_BITS - MARK_BITS as usize);
        for mark in &mut memory.marks[first..first + (1 << (BLOCK_BITS - MARK_BITS as usize))] {
            *mark &= !TEXTURE;
        }
    }

    /// Whether other banks hold the textures than for the last picture.
    pub fn layout_changed(&self, vram: &Vram) -> bool {
        let layout = (vram.regions.textures, vram.regions.texture_palettes);
        self.layouts.get(self.layout as usize) != Some(&layout)
    }

    /// There is no room for another one.
    pub fn is_full(&self, texels: &[u32]) -> bool {
        texels.len() >= MOST_TEXELS
    }

    /// A new picture begins. `texels` are the decoded ones.
    pub fn begin(&mut self, vram: &Vram, texels: &mut Vec<u32>) {
        if self.is_full(texels) || self.layouts.len() > 64 {
            self.clear();
        }
        if self.entries.is_empty() {
            texels.clear();
        }
        self.clock += 1;
        let layout = (vram.regions.textures, vram.regions.texture_palettes);
        let known = self.layouts.iter().position(|known| *known == layout);
        self.layout = known.unwrap_or_else(|| {
            self.layouts.push(layout);
            self.layouts.len() - 1
        }) as u32;
    }

    /// The texture of a polygon.
    pub fn find(
        &mut self,
        memory: &mut Memory,
        texels: &mut Vec<u32>,
        image: u32,
        palette: u32,
    ) -> Texture {
        let key = (image & IMAGE, palette, self.layout);
        let (width_bits, height_bits) = (3 + (image >> 20 & 7), 3 + (image >> 23 & 7));
        let texture = |first| Texture {
            first,
            width_bits,
            height_bits,
        };
        let known = self.entries.get_mut(&key);
        let is_new = known.is_none();
        if let Some(entry) = known {
            let mut blocks = entry.blocks.iter();
            if entry.checked_at == self.clock
                || blocks
                    .all(|&block| self.written_at[usize::from(block) % BLOCKS] <= entry.decoded_at)
            {
                entry.checked_at = self.clock;
                return texture(entry.first);
            }
        }
        let size = 1usize << (width_bits + height_bits);
        let mut entry = self.entries.remove(&key).unwrap_or_default();
        if is_new {
            entry.first = texels.len();
            texels.resize(entry.first + size, 0);
        }
        entry.decoded_at = self.clock;
        entry.checked_at = self.clock;
        entry.blocks.clear();
        let layout = self.layouts[self.layout as usize % self.layouts.len()];
        let mut source = Source {
            memory,
            layout,
            blocks: &mut entry.blocks,
        };
        let target = &mut texels[entry.first..entry.first + size];
        source.decode(target, image, palette, width_bits);
        let first = entry.first;
        self.entries.insert(key, entry);
        texture(first)
    }
}

struct Source<'a> {
    memory: &'a mut Memory,
    layout: Layout,
    blocks: &'a mut Vec<u8>,
}

/// 15 bits of colour to 18, with full alpha.
pub fn widen(color: u16) -> u32 {
    let channel = |at: u32| {
        let value = u32::from(color) >> at & 31;
        value * 2 + u32::from(value != 0)
    };
    channel(0) | channel(5) << 8 | channel(10) << 16 | 31 << ALPHA
}

impl Source<'_> {
    /// Remembers which memory is used.
    fn watch(&mut self, banks: u16, address: u32) {
        for bank in (0..9).filter(|bank| banks >> bank & 1 != 0) {
            let place = Vram::place(bank, address & !15);
            self.memory.mark(place, 16, TEXTURE);
            let block = ((place - VRAM) >> BLOCK_BITS) as u8;
            if !self.blocks.contains(&block) {
                self.blocks.push(block);
            }
        }
    }

    fn texture_banks(&self, address: u32) -> u16 {
        self.layout.0[(address >> 17 & 3) as usize]
    }

    /// Texture memory, and marks it.
    fn read_image(&mut self, address: u32, size: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(size);
        for address in (address..address + size as u32).step_by(2) {
            let banks = self.texture_banks(address);
            if address & 15 == 0 || bytes.is_empty() {
                self.watch(banks, address);
            }
            bytes.extend(read_banks(self.memory, banks, address).to_le_bytes());
        }
        bytes
    }

    fn color(&mut self, address: u32) -> u16 {
        let slot = (address >> 14) as usize;
        let banks = self.layout.1.get(slot).copied().unwrap_or(0);
        self.watch(banks, address);
        read_banks(self.memory, banks, address)
    }

    fn palette(&mut self, address: u32, count: u32) -> Vec<u32> {
        (0..count)
            .map(|i| widen(self.color(address.wrapping_add(2 * i))))
            .collect()
    }

    fn decode(&mut self, target: &mut [u32], image: u32, palette: u32, width_bits: u32) {
        let address = (image & 0xFFFF) << 3;
        let count = target.len();
        let format = image >> 26 & 7;
        let colors = palette << if format == 2 { 3 } else { 4 };
        let hides_first = image >> 29 & 1 != 0;
        let with_alpha = |color: u32, alpha: u32| {
            if alpha == 0 {
                0
            } else {
                color & 0xFF_FFFF | alpha << ALPHA
            }
        };
        match format {
            2..=4 => {
                let bits = 1 << (format - 1);
                let mut palette = self.palette(colors, 1 << bits);
                if hides_first {
                    palette[0] = 0;
                }
                let bytes = self.read_image(address, count * bits / 8);
                let per_byte = 8 / bits;
                for (texels, byte) in target.chunks_mut(per_byte).zip(bytes) {
                    for (i, texel) in texels.iter_mut().enumerate() {
                        let index = usize::from(byte) >> (i * bits) & ((1 << bits) - 1);
                        *texel = palette[index];
                    }
                }
            }
            1 | 6 => {
                let palette = self.palette(colors, if format == 1 { 32 } else { 8 });
                let bytes = self.read_image(address, count);
                for (texel, byte) in target.iter_mut().zip(bytes) {
                    let byte = u32::from(byte);
                    let (index, alpha) = if format == 1 {
                        (byte & 31, (byte >> 5) * 4 + (byte >> 6))
                    } else {
                        (byte & 7, byte >> 3)
                    };
                    *texel = with_alpha(palette[index as usize], alpha);
                }
            }
            5 => self.decode_blocks(target, address, colors, width_bits),
            7 => {
                let bytes = self.read_image(address, 2 * count);
                for (texel, &pair) in target.iter_mut().zip(bytes.as_chunks().0) {
                    let color = u16::from_le_bytes(pair);
                    *texel = with_alpha(widen(color), if color >> 15 != 0 { 31 } else { 0 });
                }
            }
            _ => {}
        }
    }

    /// Format 5: blocks of 4 by 4 texels with up to four colours each.
    fn decode_blocks(&mut self, target: &mut [u32], address: u32, colors: u32, width_bits: u32) {
        let blocks = self.read_image(address, target.len() / 4);
        let infos = 0x2_0000 | (address & 0x1_FFFF) >> 1 | (address >> 18 & 1) << 16;
        let infos = self.read_image(infos, target.len() / 8);
        let width = 1usize << width_bits;
        for (i, (rows, &info)) in blocks
            .as_chunks::<4>()
            .0
            .iter()
            .zip(infos.as_chunks().0)
            .enumerate()
        {
            let info = u16::from_le_bytes(info);
            let at = colors.wrapping_add(4 * u32::from(info & 0x3FFF));
            let mode = info >> 14;
            let given = [3, 2, 4, 2][usize::from(mode)];
            let mut raw = [0; 4];
            for (k, raw) in raw.iter_mut().enumerate().take(given) {
                *raw = self.color(at.wrapping_add(2 * k as u32));
            }
            let mix = |a: u32, b: u32, shift: u32| {
                let part = |at: u32| {
                    let [x, y] = [raw[0], raw[1]].map(|color| u32::from(color) >> at & 31);
                    (x * a + y * b) >> shift << at
                };
                widen((part(0) | part(5) | part(10)) as u16)
            };
            let mut palette = raw.map(widen);
            match mode {
                0 => palette[3] = 0,
                1 => (palette[2], palette[3]) = (mix(1, 1, 1), 0),
                3 => (palette[2], palette[3]) = (mix(5, 3, 3), mix(3, 5, 3)),
                _ => {}
            }
            let corner = i / (width / 4) * 4 * width + i % (width / 4) * 4;
            for (row, bits) in rows.iter().enumerate() {
                let first = corner + row * width;
                for (k, texel) in target[first..first + 4].iter_mut().enumerate() {
                    *texel = palette[usize::from(bits >> (2 * k) & 3)];
                }
            }
        }
    }
}

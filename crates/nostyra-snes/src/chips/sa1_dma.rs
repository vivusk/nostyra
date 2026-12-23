//! SA-1 DMA: plain copies and the two bitmap-to-tile conversions.

use crate::chips::sa1::{set_byte, Sa1, CONVERSION_READY, DMA_DONE};
use crate::memory_map::{MemoryMap, CHIP_RAM_AT, SRAM_AT};

const ENABLED: u8 = 0x80;
const CONVERT: u8 = 0x20;
/// Conversion source: BW-RAM bitmap (type 1) instead of the pixel registers (type 2).
const FROM_BITMAP: u8 = 0x10;
const TO_RAM: u8 = 0x04;
const IRAM_MASK: usize = 0x7FF;

/// Turns eight pixels into one row of SNES bitplanes (plane 0 first).
fn to_planes(pixels: impl Iterator<Item = u8>) -> [u8; 8] {
    let mut planes = [0u8; 8];
    for pixel in pixels {
        for (bit, plane) in planes.iter_mut().enumerate() {
            *plane = *plane << 1 | pixel >> bit & 1;
        }
    }
    planes
}

/// Offset of a bitplane's byte inside a tile: planes come in interleaved pairs.
fn plane_offset(plane: usize, row: usize) -> usize {
    plane / 2 * 16 + row * 2 + plane % 2
}

/// Feeds a SNES DMA with tiles converted from a BW-RAM bitmap.
pub struct TileSource {
    /// Bytes delivered so far.
    position: usize,
    bitmap: usize,
    bits_per_pixel: usize,
    /// Tiles per bitmap row.
    columns: usize,
    tile: [u8; 64],
}

impl TileSource {
    pub fn next(&mut self, map: &MemoryMap) -> u8 {
        let size = self.bits_per_pixel * 8;
        let within = self.position % size;
        if within == 0 {
            self.convert(map, self.position / size);
        }
        self.position += 1;
        self.tile[within]
    }

    fn convert(&mut self, map: &MemoryMap, tile: usize) {
        let bits = self.bits_per_pixel;
        // Eight pixels are `bits` bytes.
        let stride = self.columns * bits;
        let start = self.bitmap + tile / self.columns * 8 * stride + tile % self.columns * bits;
        for row in 0..8 {
            let mut line = [0u8; 8];
            for (i, byte) in line[..bits].iter_mut().enumerate() {
                let offset = start + row * stride + i;
                *byte = map.data[SRAM_AT + (offset & (map.sram_size - 1))];
            }
            let line = u64::from_le_bytes(line);
            let planes = to_planes((0..8).map(|x| (line >> (x * bits)) as u8));
            for (plane, &byte) in planes[..bits].iter().enumerate() {
                self.tile[plane_offset(plane, row)] = byte;
            }
        }
    }
}

impl Sa1 {
    fn bits_per_pixel(&self) -> usize {
        8 >> (self.bus.conversion & 3).min(2)
    }

    /// $2230-$2239.
    pub(super) fn write_dma_register(&mut self, register: u16, value: u8) {
        let set = |address: &mut u32, byte: u16| {
            let shift = u32::from(byte) * 8;
            *address = *address & !(0xFF << shift) | u32::from(value) << shift;
        };
        match register {
            0x2230 => {
                self.bus.dma_control = value;
                if value & ENABLED == 0 {
                    self.bus.conversion_line = 0;
                }
            }
            0x2231 => {
                self.bus.conversion = value;
                if value & 0x80 != 0 {
                    self.bus.converting = false;
                }
            }
            0x2232..=0x2234 => set(&mut self.bus.dma_source, register - 0x2232),
            0x2235..=0x2237 => {
                set(&mut self.bus.dma_target, register - 0x2235);
                self.start_dma(register);
            }
            _ => set_byte(&mut self.bus.dma_count, register & 1 != 0, value),
        }
    }

    /// The last address byte the chosen target needs starts the transfer.
    fn start_dma(&mut self, register: u16) {
        let control = self.bus.dma_control;
        if control & ENABLED == 0 {
            return;
        }
        if control & CONVERT == 0 {
            let last = if control & TO_RAM != 0 {
                0x2237
            } else {
                0x2236
            };
            if register == last {
                self.copy(control);
            }
        } else if control & FROM_BITMAP != 0 && register == 0x2236 {
            self.bus.converting = true;
            self.bus.snes_flags |= CONVERSION_READY;
        }
    }

    fn copy(&mut self, control: u8) {
        let ram_mask = self.map.sram_size.wrapping_sub(1);
        let from_ram = control & 3 == 1;
        for _ in 0..self.bus.dma_count {
            let source = self.bus.dma_source;
            let value = match control & 3 {
                0 => self.map.peek(source),
                1 if self.map.sram_size > 0 => {
                    self.map.data[SRAM_AT + (source as usize & 0x3_FFFF & ram_mask)]
                }
                2 => self.map.data[CHIP_RAM_AT + (source as usize & IRAM_MASK)],
                _ => 0,
            };
            let target = self.bus.dma_target as usize;
            if control & TO_RAM == 0 {
                self.map.data[CHIP_RAM_AT + (target & IRAM_MASK)] = value;
            } else if self.map.sram_size > 0 {
                self.map.data[SRAM_AT + (target & 0x3_FFFF & ram_mask)] = value;
            }
            self.bus.dma_source = source.wrapping_add(1) & 0xFF_FFFF;
            self.bus.dma_target = self.bus.dma_target.wrapping_add(1) & 0xFF_FFFF;
        }
        let slow = from_ram || control & TO_RAM != 0;
        self.clock += i32::from(self.bus.dma_count) * if slow { 4 } else { 2 };
        self.idle.dirty = true;
        self.raise(DMA_DONE);
    }

    /// $2240-$224F: type 2 conversion turns each group of eight pixels into a tile row.
    pub(super) fn write_pixel(&mut self, index: usize, value: u8) {
        self.bus.pixels[index] = value;
        let wanted = self.bus.dma_control & (ENABLED | CONVERT | FROM_BITMAP);
        if index % 8 != 7 || wanted != ENABLED | CONVERT {
            return;
        }
        let bits = self.bits_per_pixel();
        let line = usize::from(self.bus.conversion_line);
        let pixels = self.bus.pixels;
        let planes = to_planes(pixels[line % 2 * 8..][..8].iter().copied());
        // Two tiles fit the buffer, so the SNES can fetch one while the other fills.
        let tile = self.bus.dma_target as usize + line / 8 * bits * 8;
        for (plane, &byte) in planes[..bits].iter().enumerate() {
            self.map.data[CHIP_RAM_AT + ((tile + plane_offset(plane, line % 8)) & IRAM_MASK)] =
                byte;
        }
        self.bus.conversion_line = (self.bus.conversion_line + 1) % 16;
    }

    /// A SNES DMA from BW-RAM while a type 1 conversion is on.
    pub fn tile_source(&self, address: u32) -> Option<TileSource> {
        let in_ram = address & 0xF0_0000 == 0x40_0000;
        (self.bus.converting && in_ram && self.map.sram_size > 0).then(|| {
            let bits_per_pixel = self.bits_per_pixel();
            TileSource {
                position: (address.wrapping_sub(self.bus.dma_source) & 0x3_FFFF) as usize,
                bitmap: self.bus.dma_source as usize,
                bits_per_pixel,
                columns: 1 << (self.bus.conversion >> 2 & 7).min(5),
                tile: [0; 64],
            }
        })
    }
}

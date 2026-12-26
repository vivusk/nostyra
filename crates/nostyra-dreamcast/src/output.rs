//! A finished tile on its way to video memory, and from there to the screen.

use crate::face::{BLOCKS, SIDE};
use crate::paint::Colors;
use crate::pvr::{reg, Registers};
use crate::scene::{Scene, Target, Tile};
use crate::vram::{narrow, Vram, VRAM};

/// The colours of a tile as they go to memory.
pub struct Output {
    x: u32,
    y: u32,
    bytes: Vec<u8>,
}

/// What is added before the lower bits are cut off.
const PATTERN: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

impl Output {
    pub fn new() -> Self {
        Self {
            x: 0,
            y: 0,
            bytes: Vec::new(),
        }
    }

    pub fn set(&mut self, tile: &Tile, scene: &Scene, colors: &[Colors; BLOCKS]) {
        (self.x, self.y) = (tile.x * SIDE as u32, tile.y * SIDE as u32);
        let control = scene.target.control;
        let size = scene.target.bytes_per_dot() as usize;
        self.bytes.resize(SIDE * SIDE * size, 0);
        let extra = control >> 8 & 0xFF;
        let limit = control >> 16 & 0xFF;
        let mixes = control >> 3 & 1 != 0;
        for ((block, colors), bytes) in colors
            .iter()
            .enumerate()
            .zip(self.bytes.chunks_exact_mut(8 * size))
        {
            for (lane, bytes) in bytes.chunks_exact_mut(size).enumerate() {
                let [a, r, g, b] = [0, 1, 2, 3].map(|channel| u32::from(colors[channel][lane]));
                let step = if mixes {
                    PATTERN[block / 4 % 4][lane % 4]
                } else {
                    0
                };
                let (five, six, four) = (
                    |part: u32| (part + step / 2).min(255) >> 3,
                    |part: u32| (part + step / 4).min(255) >> 2,
                    |part: u32| (part + step).min(255) >> 4,
                );
                let dot = match control & 7 {
                    0 => five(r) << 10 | five(g) << 5 | five(b) | extra >> 7 << 15,
                    1 => five(r) << 11 | six(g) << 5 | five(b),
                    2 => a >> 4 << 12 | four(r) << 8 | four(g) << 4 | four(b),
                    3 => five(r) << 10 | five(g) << 5 | five(b) | u32::from(a >= limit) << 15,
                    6 => a << 24 | r << 16 | g << 8 | b,
                    _ => extra << 24 | r << 16 | g << 8 | b,
                };
                bytes.copy_from_slice(&dot.to_le_bytes()[..size]);
            }
        }
    }

    pub fn write(&self, target: &Target, vram: &mut Vram) {
        let size = target.bytes_per_dot();
        let [left, right, top, bottom] = target.clip;
        let end = (self.x + SIDE as u32).min(right + 1);
        let start = self.x.max(left);
        if start >= end {
            return;
        }
        for (y, row) in (self.y..).zip(self.bytes.chunks_exact(SIDE * size as usize)) {
            if y < top || y > bottom {
                continue;
            }
            let bytes = &row[((start - self.x) * size) as usize..((end - self.x) * size) as usize];
            let at = (target.address & 0x00FF_FFFC)
                .wrapping_add(y * target.stride)
                .wrapping_add(start * size);
            if target.is_texture() {
                let at = at as usize & (VRAM - 1);
                let bytes = &bytes[..bytes.len().min(VRAM - at)];
                vram.data[at..at + bytes.len()].copy_from_slice(bytes);
                vram.touch(at);
                vram.touch(at + bytes.len() - 1);
            } else if at.is_multiple_of(4) && bytes.len().is_multiple_of(4) {
                for (at, word) in (at..).step_by(4).zip(bytes.as_chunks::<4>().0) {
                    vram.write32(at, u32::from_le_bytes(*word));
                }
            } else {
                for (at, byte) in (at..).zip(bytes) {
                    let place = narrow(at) & (VRAM - 1);
                    vram.data[place] = *byte;
                    vram.touch(place);
                }
            }
        }
    }
}

impl Target {
    /// It is used as a texture later, so it lies in memory like one.
    pub fn is_texture(&self) -> bool {
        self.address >> 24 & 1 != 0
    }

    /// Whether it may cover a byte, given as the processor sees video memory.
    pub fn covers(&self, place: u32) -> bool {
        let at = if place >> 24 & 1 == 0 {
            place as usize & (VRAM - 1)
        } else {
            narrow(place)
        };
        let start = self.address & 0x007F_FFFC;
        let size = (self.clip[3] + 1) * self.stride + 0x2000;
        // Where that is for textures.
        let (start, size) = if self.is_texture() {
            (start as usize, size as usize)
        } else {
            ((start as usize & 0x3F_FFFC) * 2, size as usize * 2)
        };
        at.wrapping_sub(start) & (VRAM - 1) < size
    }
}

/// A picture for the screen.
#[derive(Default)]
pub struct Picture {
    pub dots: Vec<u32>,
    pub width: usize,
    pub height: usize,
}

/// What the beam shows now.
pub fn show(registers: &Registers, vram: &Vram, picture: &mut Picture) {
    let control = registers.get(reg::SHOW_CONTROL);
    let size = registers.get(reg::SHOW_SIZE);
    let kind = control >> 2 & 3;
    let bytes_per_dot = [2, 2, 3, 4][kind as usize];
    let row_bytes = ((size & 0x3FF) + 1) * 4;
    let width = (row_bytes / bytes_per_dot).clamp(8, 1024) as usize;
    let lines = (size >> 10 & 0x3FF) + 1;
    let stride = row_bytes + (size >> 20 & 0x3FF).wrapping_sub(1).wrapping_mul(4);
    let is_interlaced = registers.is_interlaced();
    let height = if is_interlaced { lines * 2 } else { lines }.clamp(8, 600);
    (picture.width, picture.height) = (width, height as usize);
    picture.dots.resize(width * height as usize, 0);
    let is_off = control & 1 == 0 || registers.get(reg::VIDEO_CONTROL) >> 3 & 1 != 0;
    if is_off {
        picture.dots.fill(0);
        return;
    }
    let fields = [registers.get(reg::SHOW_1), registers.get(reg::SHOW_2)];
    for (y, row) in (0..).zip(picture.dots.chunks_exact_mut(width)) {
        let (start, line) = if is_interlaced {
            (fields[y as usize & 1], y / 2)
        } else {
            (fields[0], y)
        };
        let start = (start & 0x007F_FFFC).wrapping_add(line * stride);
        let byte = |at: u32| u32::from(vram.data[narrow(start.wrapping_add(at)) & (VRAM - 1)]);
        for (x, dot) in (0..).zip(row) {
            let at = x * bytes_per_dot;
            *dot = match kind {
                0 => {
                    let color = byte(at) | byte(at + 1) << 8;
                    let part = |at: u32| ((color >> at & 31) * 33) >> 2;
                    part(10) << 16 | part(5) << 8 | part(0)
                }
                1 => {
                    let color = byte(at) | byte(at + 1) << 8;
                    let part = |at: u32| ((color >> at & 31) * 33) >> 2;
                    part(11) << 16 | (((color >> 5 & 63) * 65) >> 4) << 8 | part(0)
                }
                _ => byte(at + 2) << 16 | byte(at + 1) << 8 | byte(at),
            };
        }
    }
}

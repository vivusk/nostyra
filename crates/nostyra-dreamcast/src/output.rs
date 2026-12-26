//! A finished tile on its way to video memory, and from there to the screen.

// Loops over the lanes of several arrays read better with a number.
#![allow(clippy::needless_range_loop)]

use crate::face::{BLOCKS, LANES, SIDE};
use crate::paint::Colors;
use crate::pvr::{reg, Registers};
use crate::scene::{Scene, Target, Tile};
use crate::texture::{five, six};
use crate::vram::{narrow, Vram, VRAM};

/// The colours of a tile as they go to memory.
pub struct Output {
    x: u32,
    y: u32,
    bytes: Vec<u8>,
}

/// What is added before the lower bits are cut off.
const PATTERN: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// Dots with 16 bits.
#[inline(always)]
fn pack16(control: u32, colors: &Colors, y: usize) -> [u32; LANES] {
    let mut steps = [0; LANES];
    if control >> 3 & 1 != 0 {
        for (lane, step) in steps.iter_mut().enumerate() {
            *step = PATTERN[y % 4][lane % 4];
        }
    }
    let part = |channel: usize, bits: u32, at: u32| {
        let mut part = [0; LANES];
        for lane in 0..LANES {
            let value = u32::from(colors[channel][lane]) + (steps[lane] << 1 >> (bits - 3));
            part[lane] = value.min(255) >> (8 - bits) << at;
        }
        part
    };
    let kind = control & 7;
    let mut dots = [0; LANES];
    let [red, green, blue] = match kind {
        1 => [part(1, 5, 11), part(2, 6, 5), part(3, 5, 0)],
        2 => [part(1, 4, 8), part(2, 4, 4), part(3, 4, 0)],
        _ => [part(1, 5, 10), part(2, 5, 5), part(3, 5, 0)],
    };
    // What the rest of the bits says depends on the kind.
    let (extra, limit) = (control >> 15 & 1, control >> 16 & 0xFF);
    for lane in 0..LANES {
        let alpha = u32::from(colors[0][lane]);
        let upper = match kind {
            0 => extra << 15,
            1 => 0,
            2 => alpha >> 4 << 12,
            _ => u32::from(alpha >= limit) << 15,
        };
        dots[lane] = upper | red[lane] | green[lane] | blue[lane];
    }
    dots
}

/// Dots with 24 or 32 bits.
#[inline(always)]
fn pack32(control: u32, colors: &Colors) -> [u32; LANES] {
    let mut dots = [0; LANES];
    for lane in 0..LANES {
        let [alpha, red, green, blue] =
            [0, 1, 2, 3].map(|channel| u32::from(colors[channel][lane]));
        let upper = if control & 7 == 6 {
            alpha
        } else {
            control >> 8 & 0xFF
        };
        dots[lane] = upper << 24 | red << 16 | green << 8 | blue;
    }
    dots
}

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
        for (block, (colors, bytes)) in colors
            .iter()
            .zip(self.bytes.chunks_exact_mut(LANES * size))
            .enumerate()
        {
            let dots = if size == 2 {
                pack16(control, colors, block / 4)
            } else {
                pack32(control, colors)
            };
            for (bytes, dot) in bytes.chunks_exact_mut(size).zip(dots) {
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

    /// Whether it may cover one of `size` bytes from a place, given as the processor sees video
    /// memory.
    pub fn covers(&self, place: u32, size: u32) -> bool {
        let first_row = self.clip[2] * self.stride;
        let end = self.clip[3] * self.stride + (self.clip[1] + 1) * self.bytes_per_dot();
        let view = self.address & 1 << 24;
        let own = wide_area(
            view + (self.address & 0x007F_FFFC) + first_row,
            end - first_row.min(end),
        );
        let other = wide_area(place, size);
        // Memory goes on at its beginning.
        let distance = |from: usize, to: usize| to.wrapping_sub(from) & (VRAM - 1);
        distance(own.0, other.0) < own.1 || distance(other.0, own.0) < other.1
    }
}

/// Where an area is for textures: start and size. In the 32-bit view, it takes every second
/// word of an area that is twice as large.
fn wide_area(place: u32, size: u32) -> (usize, usize) {
    if place >> 24 & 1 == 0 {
        (place as usize & (VRAM - 1), size as usize)
    } else {
        ((place as usize & 0x3F_FFFC) * 2, (size as usize + 3) * 2)
    }
}

/// The rows that the beam reads: bytes in one, from one to the next, and how many.
fn shown_rows(registers: &Registers) -> (u32, u32, u32) {
    let size = registers.get(reg::SHOW_SIZE);
    let row_bytes = ((size & 0x3FF) + 1) * 4;
    // The gap counts from 1.
    let stride = row_bytes + (size >> 20 & 0x3FF) * 4 - 4;
    (row_bytes, stride, (size >> 10 & 0x3FF) + 1)
}

/// The two fields that the beam shows: start and size in the 32-bit view.
pub fn shown_areas(registers: &Registers) -> [(u32, u32); 2] {
    let (row_bytes, stride, rows) = shown_rows(registers);
    let bytes = (rows - 1) * stride + row_bytes;
    [reg::SHOW_1, reg::SHOW_2]
        .map(|register| (registers.get(register) & 0x007F_FFFC | 1 << 24, bytes))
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
    let (row_bytes, stride, lines) = shown_rows(registers);
    let kind = control >> 2 & 3;
    let bytes_per_dot = [2, 2, 3, 4][kind as usize];
    let width = (row_bytes / bytes_per_dot).clamp(8, 1024) as usize;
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
        let word = |at: u32| crate::vram::word(&vram.data, start.wrapping_add(at));
        match kind {
            0 | 1 => {
                for (at, pair) in (0..).step_by(4).zip(row.chunks_mut(2)) {
                    let word = word(at);
                    for (dot, color) in pair.iter_mut().zip([word & 0xFFFF, word >> 16]) {
                        *dot = if kind == 0 {
                            five(color >> 10) << 16 | five(color >> 5) << 8 | five(color)
                        } else {
                            five(color >> 11) << 16 | six(color >> 5) << 8 | five(color)
                        };
                    }
                }
            }
            2 => {
                for (x, dot) in (0..).zip(row) {
                    let byte = |at: u32| word(at & !3) >> (8 * (at & 3)) & 0xFF;
                    *dot = byte(x * 3 + 2) << 16 | byte(x * 3 + 1) << 8 | byte(x * 3);
                }
            }
            _ => {
                for (x, dot) in (0..).zip(row) {
                    *dot = word(x * 4) & 0x00FF_FFFF;
                }
            }
        }
    }
}

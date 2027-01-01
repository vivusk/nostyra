//! A finished tile on its way to video memory, and from there to the screen.

// Loops over the lanes of several arrays read better with a number.
#![allow(clippy::needless_range_loop)]

use crate::face::{BLOCKS, LANES, SIDE};
use crate::halves;
use crate::lanes::Halves;
use crate::paint::Colors;
use crate::pvr::{reg, Registers};
use crate::scene::{Scene, Target};
use crate::texture::{five, six};
use crate::vram::{narrow, read_words, Vram, VRAM};

/// The colours of a tile as they go to memory.
pub struct Output {
    /// Its place among the tiles of the picture.
    pub number: usize,
    x: u32,
    y: u32,
    /// Dots in a row.
    width: u32,
    bytes: Vec<u8>,
}

/// Alpha, red, green and blue of a group of dots.
type Bytes = [[u16; LANES]; 4];

/// What is added before the lower bits are cut off.
const PATTERN: [[u16; LANES]; 4] = [
    [0, 8, 2, 10, 0, 8, 2, 10],
    [12, 4, 14, 6, 12, 4, 14, 6],
    [3, 11, 1, 9, 3, 11, 1, 9],
    [15, 7, 13, 5, 15, 7, 13, 5],
];

/// Dots with 16 bits.
#[inline(always)]
fn pack16(control: u32, colors: &Colors, y: usize) -> Halves {
    let steps = if control >> 3 & 1 != 0 {
        Halves::new(PATTERN[y % 4])
    } else {
        Halves::all(0)
    };
    let part = |channel: usize, bits: u32, at: u32| {
        let value = colors[channel] + steps.shifted_up(1).shifted_down(bits - 3);
        let value = value.at_most(Halves::all(255));
        value.shifted_down(8 - bits).shifted_up(at)
    };
    let kind = control & 7;
    let [red, green, blue] = match kind {
        1 => [part(1, 5, 11), part(2, 6, 5), part(3, 5, 0)],
        2 => [part(1, 4, 8), part(2, 4, 4), part(3, 4, 0)],
        _ => [part(1, 5, 10), part(2, 5, 5), part(3, 5, 0)],
    };
    // What the rest of the bits says depends on the kind.
    let (extra, limit) = (control >> 15 & 1, control >> 16 & 0xFF);
    let alpha = colors[0];
    let upper = match kind {
        0 => Halves::all((extra << 15) as u16),
        1 => Halves::all(0),
        2 => alpha.shifted_down(4).shifted_up(12),
        _ => {
            let limit = Halves::all(limit as u16);
            Halves::all(0).replaced(Halves::all(1 << 15), alpha.at_most(limit).equals(limit))
        }
    };
    // None of them has bits where another one has.
    upper + red + green + blue
}

/// Dots with 24 or 32 bits.
#[inline(always)]
fn pack32(control: u32, colors: &Bytes) -> [u32; LANES] {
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
            number: 0,
            x: 0,
            y: 0,
            width: SIDE as u32,
            bytes: Vec::new(),
        }
    }

    pub fn set(&mut self, number: usize, scene: &Scene, colors: &[Colors; BLOCKS]) {
        let tile = &scene.tiles[number];
        self.number = number;
        let is_narrowed = scene.target.is_narrowed;
        self.width = SIDE as u32 >> u32::from(is_narrowed);
        (self.x, self.y) = (tile.x * self.width, tile.y * SIDE as u32);
        let control = scene.target.control;
        let size = scene.target.bytes_per_dot() as usize;
        self.bytes.resize(self.width as usize * SIDE * size, 0);
        let blocks = self.width as usize / LANES;
        for (block, bytes) in self.bytes.chunks_exact_mut(LANES * size).enumerate() {
            let colors = if is_narrowed {
                let [left, right] = [0, 1].map(|half| colors[block * 2 + half].map(Halves::array));
                halve(&left, &right).map(Halves::new)
            } else {
                colors[block]
            };
            if size == 2 {
                bytes.copy_from_slice(&pack16(control, &colors, block / blocks).bytes());
                continue;
            }
            let dots = pack32(control, &colors.map(Halves::array)).map(u32::to_le_bytes);
            if size == 4 {
                bytes.copy_from_slice(dots.as_flattened());
            } else {
                for (bytes, [blue, green, red, _]) in bytes.as_chunks_mut().0.iter_mut().zip(dots) {
                    *bytes = [blue, green, red];
                }
            }
        }
    }

    /// `dropped` is for the lines that memory does not get.
    fn write(&self, target: &Target, vram: &mut Vram, dropped: &mut Option<&mut [u8]>) {
        let size = target.bytes_per_dot();
        let [left, right, top, bottom] = target.clip;
        let end = (self.x + self.width).min(right + 1);
        let start = self.x.max(left);
        if start >= end {
            return;
        }
        for (y, row) in (self.y..).zip(self.bytes.chunks_exact((self.width * size) as usize)) {
            if y < top || y > bottom {
                continue;
            }
            let bytes = &row[((start - self.x) * size) as usize..((end - self.x) * size) as usize];
            let lines = target.lines_of(y);
            if let (true, Some(dropped)) = (lines.is_empty(), &mut *dropped) {
                halves::put(dropped, y / 2, start * size, bytes);
            }
            for line in lines {
                let at = (target.address & 0x00FF_FFFC)
                    .wrapping_add(line * target.stride)
                    .wrapping_add(start * size);
                write_row(at, bytes, target.is_texture(), vram);
            }
        }
    }
}

/// A block of twice as many dots, with the mean of each two.
fn halve(left: &Bytes, right: &Bytes) -> Bytes {
    let mut colors = *left;
    for (channel, colors) in colors.iter_mut().enumerate() {
        for (lane, color) in colors.iter_mut().enumerate() {
            let from = if lane < LANES / 2 { left } else { right };
            let at = lane % (LANES / 2) * 2;
            *color = from[channel][at].midpoint(from[channel][at + 1]);
        }
    }
    colors
}

fn write_row(at: u32, bytes: &[u8], is_texture: bool, vram: &mut Vram) {
    if is_texture {
        let at = at as usize & (VRAM - 1);
        let bytes = &bytes[..bytes.len().min(VRAM - at)];
        vram.data[at..at + bytes.len()].copy_from_slice(bytes);
        vram.touch(at);
        vram.touch(at + bytes.len() - 1);
    } else if at.is_multiple_of(4) && bytes.len().is_multiple_of(4) {
        vram.write_words(at, bytes.as_chunks::<4>().0);
    } else {
        for (at, byte) in (at..).zip(bytes) {
            let place = narrow(at) & (VRAM - 1);
            vram.data[place] = *byte;
            vram.touch(place);
        }
    }
}

/// Puts a whole picture into memory. Threads finish tiles in any order, but where two of them
/// go to the same place, the later one of the picture stays.
pub fn write(tiles: &mut [Output], target: &Target, vram: &mut Vram) {
    tiles.sort_unstable_by_key(|tile| tile.number);
    if !target.is_half {
        for tile in &*tiles {
            tile.write(target, vram, &mut None);
        }
        return;
    }
    let mut halves = std::mem::take(&mut vram.halves);
    let mut dropped = Some(halves.begin(target.address & 0x007F_FFFC));
    for tile in tiles {
        tile.write(target, vram, &mut dropped);
    }
    let lines = [target.clip[2], target.clip[3]].map(|y| target.lines_of(y));
    let row = (target.clip[1] + 1) * target.bytes_per_dot();
    halves.end(
        &vram.data,
        target.stride,
        row.min(target.stride),
        lines[0].start..lines[1].end,
    );
    vram.halves = halves;
}

impl Target {
    /// It is used as a texture later, so it lies in memory like one. Mind that this bit means
    /// the opposite in addresses of the processor.
    pub fn is_texture(&self) -> bool {
        self.address >> 24 & 1 != 0
    }

    /// The lines in memory that line `y` of the picture becomes: none, one or more.
    fn lines_of(&self, y: u32) -> std::ops::Range<u32> {
        let until = |y: u32| (y << 10).saturating_sub(self.first).div_ceil(self.step);
        until(y)..until(y + 1)
    }

    /// Whether it may cover one of `size` bytes from a place, given as the processor sees video
    /// memory.
    pub fn covers(&self, place: u32, size: u32) -> bool {
        let first_row = self.lines_of(self.clip[2]).start * self.stride;
        let last = self.lines_of(self.clip[3]).end.max(1) - 1;
        let end = last * self.stride + (self.clip[1] + 1) * self.bytes_per_dot();
        let start = (self.address & 0x007F_FFFC).wrapping_add(first_row);
        let own = (start, end - first_row.min(end));
        // Addresses in the same view can be compared as they are. Two pictures often lie side
        // by side in the same rows, and only that tells them apart.
        let is_wide = place >> 24 & 1 == 0;
        let (own, other) = if is_wide == self.is_texture() {
            let plain = |(place, size)| (place as usize, size as usize);
            (plain(own), plain((place, size)))
        } else if is_wide {
            (widened(own), (place as usize, size as usize))
        } else {
            ((own.0 as usize, own.1 as usize), widened((place, size)))
        };
        // Memory goes on at its beginning.
        let distance = |from: usize, to: usize| to.wrapping_sub(from) & (VRAM - 1);
        distance(own.0, other.0) < own.1 || distance(other.0, own.0) < other.1
    }
}

/// Where an area of the 32-bit view is for textures: it takes every second word of one that is
/// twice as large.
fn widened((place, size): (u32, u32)) -> (usize, usize) {
    ((place as usize & 0x3F_FFFC) * 2, (size as usize + 3) * 2)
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

/// What the beam shows now. `field` says which half of the lines it is at.
pub fn show(registers: &Registers, field: u32, vram: &Vram, picture: &mut Picture) {
    let control = registers.get(reg::SHOW_CONTROL);
    let (row_bytes, stride, lines) = shown_rows(registers);
    let kind = control >> 2 & 3;
    let bytes_per_dot = [2, 2, 3, 4][kind as usize];
    let width = (row_bytes / bytes_per_dot).clamp(8, 1024) as usize;
    let is_interlaced = registers.is_interlaced();
    // A screen has at least 240 lines. Below the last one that is read, it stays black.
    let screen = lines.max(240);
    let height = if is_interlaced { screen * 2 } else { screen }.min(600);
    (picture.width, picture.height) = (width, height as usize);
    picture.dots.resize(width * height as usize, 0);
    let is_off = control & 1 == 0 || registers.get(reg::VIDEO_CONTROL) >> 3 & 1 != 0;
    if is_off {
        picture.dots.fill(0);
        return;
    }
    let fields = [reg::SHOW_1, reg::SHOW_2].map(|start| registers.get(start) & 0x007F_FFFC);
    let mut words = vec![0; row_bytes.div_ceil(4) as usize + 1];
    for (y, row) in (0..).zip(picture.dots.chunks_exact_mut(width)) {
        let (half, line) = if is_interlaced {
            (y & 1, y / 2)
        } else {
            (0, y)
        };
        if line >= lines {
            row.fill(0);
            continue;
        }
        let other = if is_interlaced && half != field {
            let address = fields[field as usize & 1];
            vram.halves.line(&vram.data, address, line, stride)
        } else {
            None
        };
        if let Some(line) = other {
            for (word, bytes) in words.iter_mut().zip(line.as_chunks::<4>().0) {
                *word = u32::from_le_bytes(*bytes);
            }
        } else {
            let start = fields[half as usize].wrapping_add(line * stride);
            read_words(&vram.data, start, &mut words);
        }
        read_row(kind, &words, row);
    }
}

/// Takes the dots of a row out of its words.
fn read_row(kind: u32, words: &[u32], row: &mut [u32]) {
    match kind {
        0 => read_pairs(words, row, |color| {
            five(color >> 10) << 16 | five(color >> 5) << 8 | five(color)
        }),
        1 => read_pairs(words, row, |color| {
            five(color >> 11) << 16 | six(color >> 5) << 8 | five(color)
        }),
        2 => {
            // Four dots in three words.
            for (dots, words) in row.chunks_mut(4).zip(words.chunks(3)) {
                let word = |i: usize| words.get(i).copied().unwrap_or(0);
                let [a, b, c] = [0, 1, 2].map(word);
                let all = [a, a >> 24 | b << 8, b >> 16 | c << 16, c >> 8];
                for (dot, color) in dots.iter_mut().zip(all) {
                    *dot = color & 0x00FF_FFFF;
                }
            }
        }
        _ => {
            for (dot, word) in row.iter_mut().zip(words) {
                *dot = word & 0x00FF_FFFF;
            }
        }
    }
}

/// Two dots in a word.
#[inline(always)]
fn read_pairs(words: &[u32], row: &mut [u32], color: impl Fn(u32) -> u32) {
    let (pairs, rest) = row.as_chunks_mut::<2>();
    for (pair, word) in pairs.iter_mut().zip(words) {
        *pair = [color(word & 0xFFFF), color(word >> 16)];
    }
    if let ([dot], Some(word)) = (rest, words.get(pairs.len())) {
        *dot = color(word & 0xFFFF);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pvr::REGISTERS;

    const PLACES: [u32; 2] = [0x20_0000, 0x60_0000];

    /// Registers of a program that draws 480 lines and keeps every second one.
    fn registers() -> Registers {
        let mut registers = Registers([0; REGISTERS]);
        for (offset, value) in [
            (reg::SHOW_CONTROL, 1 | 1 << 2),
            (reg::SYNC_CONTROL, 1 << 4),
            // 32 dots of 16 bits, 240 lines, no gap.
            (reg::SHOW_SIZE, 1 << 20 | 239 << 10 | 15),
            (reg::SHOW_1, PLACES[0]),
            (reg::SHOW_2, PLACES[1]),
        ] {
            registers.set(offset, value);
        }
        registers
    }

    /// Draws a picture whose dots all have the number of their line, plus `color`.
    fn draw(vram: &mut Vram, half: u32, color: u16) {
        let target = Target {
            address: PLACES[half as usize],
            stride: 64,
            control: 1,
            clip: [0, 31, 0, 479],
            step: 0x800,
            first: half * 0x400,
            is_narrowed: false,
            is_half: true,
        };
        let mut tiles: Vec<Output> = (0..15)
            .map(|tile| Output {
                number: tile as usize,
                x: 0,
                y: tile * 32,
                width: 32,
                bytes: (0..32 * 32)
                    .flat_map(|dot| (color + (tile * 32 + dot / 32) as u16).to_le_bytes())
                    .collect(),
            })
            .collect();
        write(&mut tiles, &target, vram);
    }

    fn shown(vram: &Vram, field: u32) -> Vec<u32> {
        let mut picture = Picture::default();
        show(&registers(), field, vram, &mut picture);
        assert_eq!((picture.width, picture.height), (32, 480));
        picture.dots.iter().step_by(32).copied().collect()
    }

    fn color(dot: u32) -> u32 {
        five(dot >> 11) << 16 | six(dot >> 5) << 8 | five(dot)
    }

    #[test]
    fn a_picture_that_loses_half_of_its_lines_is_shown_whole() {
        let mut vram = Vram::new();
        draw(&mut vram, 0, 0x1000);
        draw(&mut vram, 1, 0x4000);
        // Memory has only the lines for the beam.
        assert_eq!(vram.read32(PLACES[0] + 64) & 0xFFFF, 0x1002);
        assert_eq!(vram.read32(PLACES[1] + 64) & 0xFFFF, 0x4003);
        for (field, base) in [(0, 0x1000), (1, 0x4000)] {
            let lines = shown(&vram, field);
            assert!((0..480).all(|y| lines[y as usize] == color(base + y)));
        }
        // A line that somebody else has changed since: its partner is that of the other half.
        vram.write32(PLACES[0] + 64 * 5, 0);
        let lines = shown(&vram, 0);
        assert_eq!(lines[9..13], [0x1009, 0, 0x400B, 0x100C].map(color));
    }

    #[test]
    fn lines_are_kept_dropped_or_doubled() {
        let lines = |step: u32, first: u32| -> Vec<u32> {
            let target = Target {
                step,
                first,
                ..Target::default()
            };
            (0..8)
                .flat_map(|y| target.lines_of(y).map(move |_| y))
                .collect()
        };
        assert_eq!(lines(0x400, 0), [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(lines(0x401, 0), [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(lines(0x800, 0), [0, 2, 4, 6]);
        assert_eq!(lines(0x800, 0x400), [1, 3, 5, 7]);
        assert_eq!(lines(0x200, 0)[..5], [0, 0, 1, 1, 2]);
    }

    #[test]
    fn two_dots_become_one() {
        let row = |first: u16| [std::array::from_fn(|lane| first + 10 * lane as u16); 4];
        let halved = halve(&row(0), &row(80));
        assert_eq!(halved[3], [5, 25, 45, 65, 85, 105, 125, 145]);
    }
}

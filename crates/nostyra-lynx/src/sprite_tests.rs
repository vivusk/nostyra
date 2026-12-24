//! The sprite engine against a model that paints pixel by pixel, straight from the manual.

use crate::bus::{Ram, RAM_SIZE};
use crate::sprite::Workbench;
use crate::suzy::{register, Suzy};
use crate::test_programs::{seeds, Random};

const VIDEO: u16 = 0x6000;
const COLLISION: u16 = 0x8000;
const DEPOSITORY: u16 = 0x1F;
const BLOCKS: u16 = 0x3000;
const DATA: u16 = 0x4000;
const DATA_SIZE: usize = 0x1800;

struct Slow<'a> {
    ram: &'a mut [u8],
    /// SPRSYS and the offsets of the first size steps.
    control: u8,
    offsets: [u16; 2],
    screen: [u16; 2],
    size: [u16; 2],
    palette: [u8; 16],
}

/// The pens of a line of data; bits that end the line are lost.
fn unpack(data: &[u8], depth: usize, literal: bool) -> Vec<u8> {
    let mut bits = data
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |bit| byte >> bit & 1));
    let mut left = 8 * data.len();
    let mut take = |count: usize| {
        if left <= count {
            return None;
        }
        left -= count;
        Some(
            bits.by_ref()
                .take(count)
                .fold(0, |value, bit| value << 1 | bit),
        )
    };
    let mut pens = Vec::new();
    if literal {
        while let Some(pen) = take(depth) {
            pens.push(pen);
        }
        return pens;
    }
    while let Some(single) = take(1) {
        let Some(count) = take(4) else { break };
        if single == 0 {
            if count == 0 {
                break;
            }
            let Some(pen) = take(depth) else { break };
            pens.extend((0..=count).map(|_| pen));
            continue;
        }
        for _ in 0..=count {
            let Some(pen) = take(depth) else {
                return pens;
            };
            pens.push(pen);
        }
    }
    pens
}

impl Slow<'_> {
    fn word(&self, at: u16) -> u16 {
        u16::from_le_bytes([self.ram[usize::from(at)], self.ram[usize::from(at + 1)]])
    }

    /// Paints a pixel and returns what it hit.
    fn dot(&mut self, x: i32, y: i32, pen: u8, kind: u8, number: Option<u8>) -> u8 {
        let shift = if x & 1 == 0 { 4 } else { 0 };
        let place = |base: u16| usize::from(base) + (y * 80 + x / 2) as usize;
        let visible = match kind {
            0 | 1 => true,
            2 | 3 => pen != 0 && pen != 15,
            _ => pen != 0,
        };
        if visible {
            let byte = &mut self.ram[place(VIDEO)];
            let old = *byte >> shift & 15;
            let new = if kind == 6 { old ^ pen } else { pen };
            *byte = *byte & !(15 << shift) | new << shift;
        }
        let touches = match kind {
            1 | 5 => false,
            0 => pen != 14,
            3 | 4 => pen != 0,
            _ => pen != 0 && pen != 14,
        };
        let Some(number) = number.filter(|_| touches) else {
            return 0;
        };
        let byte = &mut self.ram[place(COLLISION)];
        let old = *byte >> shift & 15;
        *byte = *byte & !(15 << shift) | number << shift;
        if kind == 0 {
            0
        } else {
            old
        }
    }

    fn sprite(&mut self, block: u16) {
        let [control, more, collision] = [0, 1, 2].map(|at| self.ram[usize::from(block + at)]);
        if more & 4 != 0 {
            return;
        }
        let [mut data, mut x, y] = [5, 7, 9].map(|at| self.word(block + at));
        let mut at = block + 11;
        let mut next = |slow: &Self| {
            at += 2;
            slow.word(at - 2)
        };
        let reload = more >> 4 & 3;
        if reload > 0 {
            self.size = [next(self), next(self)];
        }
        let stretch = if reload > 1 { next(self) } else { 0 };
        let tilt = if reload > 2 { next(self) } else { 0 };
        if more & 8 == 0 {
            for pair in 0..8 {
                let pens = self.ram[usize::from(at) + pair];
                self.palette[2 * pair..][..2].copy_from_slice(&[pens >> 4, pens & 15]);
            }
        }
        let kind = control & 7;
        let depth = usize::from(control >> 6) + 1;
        let collides = collision & 0x20 == 0 && self.control & 0x20 == 0;
        let number = collides.then_some(collision & 15);
        let flips = [control & 0x20 != 0, control & 0x10 != 0];
        let (starts_left, starts_up) = (more & 1 != 0, more & 2 != 0);
        let first = match (starts_left, starts_up) {
            (false, false) => 0,
            (false, true) => 1,
            (true, true) => 2,
            (true, false) => 3,
        };
        let (mut tilted, mut highest) = (0u16, 0);
        'quadrants: for quadrant in first..first + 4 {
            // Down right, up right, up left, down left.
            let left = matches!(quadrant % 4, 2 | 3);
            let up = matches!(quadrant % 4, 1 | 2);
            let steps = [left != flips[0], up != flips[1]].map(|back| if back { -1 } else { 1 });
            let mut row = y.wrapping_sub(self.screen[1]) as i16;
            if up != starts_up {
                row = row.wrapping_add(steps[1]);
            }
            let mut heights = if up { 0 } else { self.offsets[1] };
            loop {
                let length = self.ram[usize::from(data)];
                if length < 2 {
                    data += 1;
                    if length == 0 {
                        break 'quadrants;
                    }
                    break;
                }
                let line =
                    &self.ram[usize::from(data) + 1..usize::from(data) + usize::from(length)];
                let pens = unpack(line, depth, more & 0x80 != 0);
                data += u16::from(length);
                heights = heights.wrapping_add(self.size[1]);
                for _ in 0..heights >> 8 {
                    let mut column = x.wrapping_sub(self.screen[0]) as i16;
                    if left != starts_left {
                        column = column.wrapping_add(steps[0]);
                    }
                    let mut widths = if left { 0 } else { self.offsets[0] };
                    for &pen in &pens {
                        widths = widths.wrapping_add(self.size[0]);
                        for _ in 0..widths >> 8 {
                            if (0..160).contains(&column) && (0..102).contains(&row) {
                                let pen = self.palette[usize::from(pen)];
                                let (column, row) = (column.into(), row.into());
                                highest = highest.max(self.dot(column, row, pen, kind, number));
                            }
                            column = column.wrapping_add(steps[0]);
                        }
                        widths &= 0xFF;
                    }
                    row = row.wrapping_add(steps[1]);
                    self.size[0] = self.size[0].wrapping_add(stretch);
                    if self.control & 0x10 != 0 {
                        self.size[1] = self.size[1].wrapping_add(stretch);
                    }
                    tilted = (tilted & 0xFF).wrapping_add(tilt);
                    x = x.wrapping_add_signed((tilted as i16) >> 8);
                }
                heights &= 0xFF;
            }
        }
        if collides && !matches!(kind, 0 | 1 | 5) {
            self.ram[usize::from(block + DEPOSITORY)] = highest;
        }
    }
}

/// Memory with a list of sprites, linked one after the other.
fn sprites(random: &mut Random, count: u16, screen: [u16; 2]) -> Box<Ram> {
    let mut ram = Box::new([0; RAM_SIZE + 4]);
    let mut data = DATA;
    for cell in &mut ram[usize::from(VIDEO)..usize::from(COLLISION) + 102 * 80] {
        *cell = random.byte();
    }
    for number in 0..count {
        let block = usize::from(BLOCKS + 0x20 * number);
        let mut bytes = [0; 0x1F];
        bytes.fill_with(|| random.byte());
        bytes[1] &= if random.chance(8) { 0xFF } else { 0xFB };
        if number == 0 {
            // Something has to set the sizes first.
            bytes[1] = bytes[1] & 0xFB | 0x10;
        }
        bytes[2] &= if random.chance(6) { 0x2F } else { 0x0F };
        let next = if number + 1 < count {
            BLOCKS + 0x20 * (number + 1)
        } else {
            0
        };
        let place = |random: &mut Random, size: u32, origin: u16| {
            origin.wrapping_add_signed(random.below(size + 80) as i16 - 40)
        };
        let small = |random: &mut Random| {
            if random.chance(2) {
                0
            } else {
                (random.below(0x60) as u16).wrapping_sub(0x30)
            }
        };
        let words = [
            next,
            data,
            place(random, 160, screen[0]),
            place(random, 102, screen[1]),
        ];
        for (at, word) in words.into_iter().enumerate() {
            bytes[3 + 2 * at..][..2].copy_from_slice(&word.to_le_bytes());
        }
        for at in 0..2 {
            let size = match random.below(4) {
                0 | 1 => 0x100,
                2 => 0x20 + random.below(0x100) as u16,
                _ => random.below(0x480) as u16,
            };
            bytes[11 + 2 * at..][..2].copy_from_slice(&size.to_le_bytes());
        }
        for at in [15, 17] {
            bytes[at..at + 2].copy_from_slice(&small(random).to_le_bytes());
        }
        ram[block..block + 0x1F].copy_from_slice(&bytes);
        for _ in 0..=random.below(4) {
            for _ in 0..random.below(8) {
                let length = 2 + random.below(16) as u8;
                ram[usize::from(data)] = length;
                for at in 1..u16::from(length) {
                    ram[usize::from(data + at)] = random.byte();
                }
                data += u16::from(length);
            }
            ram[usize::from(data)] = 1;
            data += 1;
        }
        ram[usize::from(data) - 1] = 0;
        assert!(usize::from(data - DATA) < DATA_SIZE);
    }
    ram
}

fn check(seed: u32) {
    let mut random = Random(seed.wrapping_mul(6151) + 11);
    let screen = [0, 0x4000, 0xFFF0].map(|at| at + random.below(16) as u16);
    let screen = [
        screen[random.below(3) as usize],
        screen[random.below(3) as usize],
    ];
    let count = 1 + random.below(6) as u16;
    let mut ram = sprites(&mut random, count, screen);
    let mut expected = ram.clone();
    let control = [0, 0, 0x10, 0x20][random.below(4) as usize];
    let offsets = [0x7F, 0x7F, 0, 0xFF].map(|offset| offset + 0x100 * random.below(2) as u16);
    let offsets = [
        offsets[random.below(4) as usize],
        offsets[random.below(4) as usize],
    ];

    let mut slow = Slow {
        ram: &mut expected[..],
        control,
        offsets,
        screen,
        size: [0; 2],
        palette: std::array::from_fn(|pen| pen as u8),
    };
    for number in 0..count {
        slow.sprite(BLOCKS + 0x20 * number);
    }

    let mut suzy = Suzy::default();
    suzy.set_control(control);
    for (at, value) in [
        (register::NEXT, BLOCKS),
        (register::VIDEO, VIDEO),
        (register::COLLISION, COLLISION),
        (register::DEPOSITORY, DEPOSITORY),
        (register::SCREEN_X, screen[0]),
        (register::SCREEN_Y, screen[1]),
        (register::WIDTH_OFFSET, offsets[0]),
        (register::HEIGHT_OFFSET, offsets[1]),
    ] {
        suzy.registers.set_word(at, value);
    }
    suzy.engine.start(false);
    let mut bench = Workbench::new();
    let mut clock = 0;
    while suzy.engine.busy {
        // Stopped now and then, as by interrupts.
        let deadline = clock + i64::from(1 + random.below(5000));
        clock = suzy.paint_sprites(&mut ram, &mut bench, clock, deadline);
    }
    let differs = ram.iter().zip(&expected[..]).position(|(a, b)| a != b);
    assert_eq!(differs, None, "seed {seed}: first different byte");
}

#[test]
fn sprites_look_like_the_manual_says() {
    (0..seeds(300)).for_each(check);
}

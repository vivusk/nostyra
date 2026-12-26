//! Where the picture is on the television. The places are those of Mupen64Plus-Next.

use std::ops::Range;

use crate::memory::Ram;
use crate::vi::{Vi, MAX_WIDTH};

const IMAGE: u32 = 0x10_0000;

struct Television {
    vi: Vi,
    ram: Ram,
    is_pal: bool,
}

impl Television {
    /// A picture of 32-bit pixels whose red and green say in which line they are.
    fn new(is_pal: bool, across: Range<u32>, lines: Range<u32>) -> Self {
        let mut ram = Ram::new();
        for at in 0..0x10_0000 {
            ram.write32(IMAGE + at * 4, (at / 640 + 1) << 16 | 0xE0);
        }
        let mut vi = Vi::new();
        // Neither smooth nor stretched.
        vi.registers[0] = 0x303;
        vi.registers[1] = IMAGE;
        vi.registers[2] = 640;
        vi.registers[9] = across.start << 16 | across.end;
        vi.registers[10] = lines.start << 16 | lines.end;
        vi.registers[12] = 0x400;
        vi.registers[13] = 0x400;
        Self { vi, ram, is_pal }
    }

    fn show(&mut self) {
        if let Some(screen) = self.vi.begin(self.is_pal) {
            let rows = 0..screen.place.height;
            self.vi.draw(&screen, rows, &self.ram);
        }
    }

    /// The line of RAM that is seen at a place, or 0 where it is black.
    fn line(&self, x: usize, y: usize) -> u32 {
        self.vi.pixels[y * MAX_WIDTH + x] >> 8
    }

    /// The size of the whole picture, and the part of it that is not black.
    fn seen(&self) -> ((usize, usize), Range<usize>, Range<usize>) {
        let (width, height) = (self.vi.width, self.vi.height);
        let is_seen = |(x, y): (usize, usize)| self.line(x, y) != 0;
        let columns: Vec<_> = (0..width).filter(|x| is_seen((*x, height / 2))).collect();
        let rows: Vec<_> = (0..height).filter(|y| is_seen((width / 2, *y))).collect();
        let range = |all: &[usize]| all[0]..all[all.len() - 1] + 1;
        ((width, height), range(&columns), range(&rows))
    }
}

#[test]
fn the_usual_picture_fills_everything() {
    let mut television = Television::new(false, 108..748, 37..511);
    television.show();
    assert_eq!(television.seen(), ((625, 237), 0..625, 0..237));
}

#[test]
fn a_small_picture_is_not_stretched() {
    let mut television = Television::new(false, 268..588, 149..447);
    television.show();
    assert_eq!(television.seen(), ((625, 237), 160..465, 56..205));
    assert_eq!(television.line(300, 56), 1);

    // As Rogue Squadron shows its scenes, on a television with more lines.
    let mut television = Television::new(true, 128..768, 156..506);
    television.show();
    assert_eq!(television.seen(), ((625, 288), 0..625, 56..231));
}

#[test]
fn what_lies_outside_is_cut_off() {
    let mut television = Television::new(false, 100..740, 27..517);
    television.show();
    let ((width, height), columns, rows) = television.seen();
    assert_eq!((width, height, columns, rows), (625, 237, 0..617, 0..237));
    assert_eq!(television.line(300, 0), 5);

    // Wider than the television on both sides.
    let mut television = Television::new(false, 84..756, 37..511);
    television.show();
    assert_eq!(television.seen().1, 0..625);
}

/// Windows count half-lines. The first line that is seen, and where.
#[test]
fn a_window_can_begin_in_the_middle_of_a_line() {
    for (top, line, y) in [
        (5, 16, 0),
        (15, 11, 0),
        (33, 2, 0),
        (34, 2, 0),
        (36, 1, 0),
        (38, 1, 1),
        (41, 1, 2),
    ] {
        let mut television = Television::new(false, 108..748, top..top + 474);
        television.show();
        let rows = television.seen().2;
        assert_eq!((television.line(300, y), rows.start), (line, y), "{top}");
    }
}

/// Nothing of the last picture stays around the next one.
#[test]
fn a_picture_that_shrinks_has_black_around_it() {
    let mut television = Television::new(false, 108..748, 37..511);
    television.show();
    television.vi.registers[9] = 268 << 16 | 588;
    television.show();
    assert_eq!(television.seen().1, 160..465);
}

/// The odd field comes first, half a line above the other one, and games begin it with the
/// first line in RAM.
#[test]
fn two_fields_lie_between_each_other() {
    let mut television = Television::new(false, 108..428, 37..511);
    let registers = &mut television.vi.registers;
    registers[0] |= 1 << 6;
    registers[6] = 524;
    registers[2] = 1280;
    for (is_odd, first, top) in [(true, 0, 35), (false, 640 * 4, 37)] {
        television.vi.odd_field = is_odd;
        television.vi.registers[1] = IMAGE + first;
        television.vi.registers[10] = top << 16 | (top + 474);
        television.show();
    }
    assert_eq!(television.vi.height, 474);
    for y in 0..474 {
        assert_eq!(television.line(100, y), y as u32 + 1);
    }
}

/// Not every program begins the odd field earlier. The fields are then not at the same height,
/// and each one keeps its lines while the other one is drawn.
#[test]
fn a_field_does_not_erase_the_other_one() {
    let mut television = Television::new(false, 108..428, 37..511);
    let registers = &mut television.vi.registers;
    registers[0] |= 1 << 6;
    registers[6] = 524;
    registers[2] = 1280;
    let mut show = |is_odd, lines: Range<u32>| {
        television.vi.odd_field = is_odd;
        television.vi.registers[1] = IMAGE + if is_odd { 640 * 4 } else { 0 };
        television.vi.registers[10] = lines.start << 16 | lines.end;
        television.show();
        let lit = |y: &usize| television.line(100, *y) != 0;
        [0, 1].map(|first| (first..474).step_by(2).filter(lit).count())
    };
    show(true, 37..511);
    assert_eq!(show(false, 37..511), [236, 237]);
    assert_eq!(show(true, 37..511), [236, 237]);
    // Nothing of a larger picture stays, in the lines of either field.
    assert_eq!(show(false, 137..411), [236, 137]);
    assert_eq!(show(true, 137..411), [137, 137]);
}

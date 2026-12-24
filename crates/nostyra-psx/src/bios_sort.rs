//! Sorting and searching arrays in the built-in BIOS. The program brings the function that
//! compares two elements, so the work is cut into pieces, with one comparison between each.
//! What has to be remembered meanwhile lies on the program's stack.

use crate::bios::{reg, stub};
use crate::console::Console;
use crate::memory::RAM;

/// Offsets in the part of the stack that belongs to the function. The first words are for
/// the function that is called.
mod frame {
    pub const SIZE: u32 = 0x40;
    pub const KIND: u32 = 0x10;
    pub const BASE: u32 = 0x14;
    pub const COUNT: u32 = 0x18;
    pub const WIDTH: u32 = 0x1C;
    pub const COMPARE: u32 = 0x20;
    pub const KEY: u32 = 0x24;
    /// The part of the array that is still in question: first element, and the one behind.
    pub const LOW: u32 = 0x28;
    pub const HIGH: u32 = 0x2C;
    /// Which element the program is comparing.
    pub const MIDDLE: u32 = 0x30;
    /// The element that is on its way to its place.
    pub const NEXT: u32 = 0x34;
    pub const BACK: u32 = 0x38;
}

mod kind {
    pub const SORT: u32 = 0;
    pub const SEARCH_ALL: u32 = 1;
    pub const SEARCH_HALVES: u32 = 2;
}

impl Console {
    /// `qsort`. Elements that are the same stay in their order: a program that sorts the same
    /// list again and again sees it settle.
    pub(crate) fn sort(&mut self, [base, count, width]: [u32; 3], compare: u32) {
        if count < 2 {
            return;
        }
        self.start_comparing(kind::SORT, [base, count, width], compare, 0);
        self.poke_frame(frame::NEXT, 1);
        self.poke_frame(frame::HIGH, 1);
        self.compare_next();
    }

    /// `bsearch` in a sorted array, or `lsearch` in any.
    pub(crate) fn search(&mut self, is_sorted: bool) {
        let [key, base, count, width, compare] = [0, 1, 2, 3, 4].map(|i| self.arg(i));
        if count == 0 {
            return self.give(0);
        }
        let kind = if is_sorted {
            kind::SEARCH_HALVES
        } else {
            kind::SEARCH_ALL
        };
        self.start_comparing(kind, [base, count, width], compare, key);
        self.poke_frame(frame::HIGH, count);
        self.compare_next();
    }

    fn poke_frame(&mut self, offset: u32, value: u32) {
        self.poke_in(self.cpu.r[reg::SP], offset, value);
    }

    fn start_comparing(&mut self, kind: u32, array: [u32; 3], compare: u32, key: u32) {
        let [base, count, width] = array;
        self.cpu.r[reg::SP] = self.cpu.r[reg::SP].wrapping_sub(frame::SIZE);
        for (offset, value) in [
            (frame::KIND, kind),
            (frame::BASE, base),
            (frame::COUNT, count),
            (frame::WIDTH, width),
            (frame::COMPARE, compare),
            (frame::KEY, key),
            (frame::LOW, 0),
            (frame::BACK, self.cpu.r[reg::RA]),
        ] {
            self.poke_frame(offset, value);
        }
    }

    /// Lets the program compare the key, or the element on its way, with one in the part that
    /// is in question.
    fn compare_next(&mut self) {
        let sp = self.cpu.r[reg::SP];
        let field = |offset| self.peek_in(sp, offset);
        let (low, high) = (field(frame::LOW), field(frame::HIGH));
        let middle = if field(frame::KIND) == kind::SEARCH_ALL {
            low
        } else {
            low.wrapping_add(high.wrapping_sub(low) / 2)
        };
        let (base, width) = (field(frame::BASE), field(frame::WIDTH));
        let element = |n: u32| base.wrapping_add(n.wrapping_mul(width));
        let first = if field(frame::KIND) == kind::SORT {
            element(field(frame::NEXT))
        } else {
            field(frame::KEY)
        };
        let compare = field(frame::COMPARE);
        self.cpu.r[reg::A0] = first;
        self.cpu.r[reg::A0 + 1] = element(middle);
        self.poke_frame(frame::MIDDLE, middle);
        self.clock += 20;
        self.call(compare, stub::AFTER_COMPARE);
    }

    /// The program has compared two elements.
    pub(crate) fn go_on_comparing(&mut self) {
        let sp = self.cpu.r[reg::SP];
        let result = self.cpu.r[reg::V0] as i32;
        let field = |offset| self.peek_in(sp, offset);
        let kind = field(frame::KIND);
        let middle = field(frame::MIDDLE);
        let (mut low, mut high) = (field(frame::LOW), field(frame::HIGH));
        if kind != kind::SORT && result == 0 {
            let offset = middle.wrapping_mul(field(frame::WIDTH));
            let found = field(frame::BASE).wrapping_add(offset);
            return self.end_comparing(found);
        }
        if result < 0 && kind != kind::SEARCH_ALL {
            high = middle;
        } else {
            low = middle.wrapping_add(1);
        }
        if low >= high {
            if kind != kind::SORT {
                return self.end_comparing(0);
            }
            let next = field(frame::NEXT);
            let array = [frame::BASE, frame::WIDTH].map(field);
            let is_last = next.wrapping_add(1) >= field(frame::COUNT);
            self.move_element(array, next, low);
            if is_last {
                return self.end_comparing(0);
            }
            (low, high) = (0, next.wrapping_add(1));
            self.poke_frame(frame::NEXT, high);
        }
        self.poke_frame(frame::LOW, low);
        self.poke_frame(frame::HIGH, high);
        self.compare_next();
    }

    fn end_comparing(&mut self, result: u32) {
        let sp = self.cpu.r[reg::SP];
        self.cpu.pc = self.peek_in(sp, frame::BACK);
        self.cpu.r[reg::RA] = self.cpu.pc;
        self.cpu.r[reg::SP] = sp.wrapping_add(frame::SIZE);
        self.give(result);
    }

    /// Puts an element of an array further to the front; those between move up.
    fn move_element(&mut self, [base, width]: [u32; 2], from: u32, to: u32) {
        let limit = |size: u64| size.min(RAM as u64) as u32;
        let between = limit(u64::from(from.saturating_sub(to)) * u64::from(width));
        if between == 0 {
            return;
        }
        let width = limit(width.into());
        let target = base.wrapping_add(to.wrapping_mul(width));
        let source = base.wrapping_add(from.wrapping_mul(width));
        let element: Vec<u8> = (0..width)
            .map(|i| self.peek8(source.wrapping_add(i)))
            .collect();
        for i in (0..between).rev() {
            let byte = self.peek8(target.wrapping_add(i));
            self.poke8(target.wrapping_add(width).wrapping_add(i), byte);
        }
        self.poke_bytes(target, &element);
        self.clock += u64::from(between) + u64::from(width);
    }
}

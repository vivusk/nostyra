//! Leaves out pictures while the computer cannot keep up, for those who choose it.
//!
//! Most programs have two buffers: one is shown while the other is drawn to. When too much
//! time is owed, a whole picture is left out and the television keeps the one before; never
//! two in a row. The machine itself goes on as fast as ever.
//!
//! Only programs that begin every picture with an empty screen qualify, as the others may
//! go on with what is missing. One buffer, or drawing somewhere else first, is drawn whole.

use std::collections::HashMap;

use super::registers::bits;
use super::scene::{Corner, Lines, Shape, Show};
use super::Gs;
use crate::vu::planned::sum;

/// The computer has to be so much faster than needed. The app that runs the core takes time
/// of its own, which cannot be seen here, and sound breaks off before every bit is used up.
const RESERVE: f64 = 1.15;
/// Fields that may be owed; a program that stops for longer owes no more than that.
const MOST_OWED: f64 = 4.0;
/// From so many fields owed on, a picture is left out.
const TOO_MUCH: f64 = 0.5;
/// With more programs than that in store, all are forgotten.
const MOST_PROGRAMS: usize = 1 << 12;
/// Pictures in a row that must have begun with an empty screen.
const EMPTY_BEFORE: u32 = 2;

#[derive(Default)]
pub struct Low {
    chosen: bool,
    /// Fields that the machine is behind.
    owed: f64,
    /// Pages of the two buffers shown last, and the pixels of the newer one.
    shown: [Option<u32>; 2],
    pixels: u64,
    /// The buffer of the picture in the making.
    drawn: Option<u32>,
    left_out: bool,
    /// The buffer whose picture is missing.
    missing: Option<u32>,
    /// The shapes of now go to the picture that is left out.
    now: bool,
    /// Pixels emptied since the picture began; None once something else was drawn.
    emptied: Option<u64>,
    begins_empty: bool,
    empty_before: u32,
    /// Programs of vector unit 1 by the content of its memory and their start: how long they
    /// took, and whether they drew.
    programs: HashMap<(u64, u32), (u32, bool)>,
    /// The content now, once it is known.
    content: Option<u64>,
    packets: u32,
}

impl Low {
    pub fn choose(&mut self, on: bool) {
        self.chosen = on;
        if !on {
            // What is missing now is drawn soon.
            self.missing = None;
        }
    }

    pub fn is_chosen(&self) -> bool {
        self.chosen
    }

    /// A call took so many fields' time for so many fields.
    pub fn took(&mut self, time: f64, fields: f64) {
        self.owed = (self.owed + time * RESERVE - fields).clamp(0.0, MOST_OWED);
    }

    /// Shapes go to a buffer from now on: whether they are left out.
    pub(super) fn draws_to(&mut self, page: u32) -> bool {
        self.now = false;
        let turns = self.shown[1].is_some() && self.shown.contains(&Some(page));
        if !self.chosen || !turns {
            return false;
        }
        if self.drawn != Some(page) {
            self.begin(page);
        }
        self.now = self.left_out;
        self.now
    }

    fn begin(&mut self, page: u32) {
        if !self.left_out {
            // One that was left out tells nothing.
            self.empty_before = if self.begins_empty {
                self.empty_before + 1
            } else {
                0
            };
        }
        self.left_out = !self.left_out && self.owed > TOO_MUCH && self.empty_before >= EMPTY_BEFORE;
        self.drawn = Some(page);
        self.emptied = Some(0);
        self.begins_empty = false;
        if self.left_out {
            self.missing = Some(page);
        } else if self.missing == Some(page) {
            self.missing = None;
        }
    }

    pub fn leaves_out(&self) -> bool {
        self.now
    }

    /// Whether the television gets this picture.
    pub(super) fn shows(&mut self, show: &Show) -> bool {
        let Some(circuit) = show.circuits.iter().find(|c| c.size[0] > 0) else {
            return true;
        };
        let page = circuit.base / 32;
        if self.shown[0] != Some(page) {
            self.shown = [Some(page), self.shown[0]];
        }
        let lines = match show.lines {
            Lines::All => circuit.size[1],
            Lines::Upper | Lines::Lower => circuit.size[1] / 2,
        };
        self.pixels = u64::from(circuit.size[0]) * u64::from(lines);
        self.missing != Some(page)
    }

    /// How long a program of vector unit 1 takes that is left out with the picture. One that
    /// draws nothing may be what later ones need, so it runs.
    pub fn instead_of(&mut self, code: &[u8], pc: u32) -> Option<u32> {
        if !self.now {
            return None;
        }
        let content = self.content(code);
        let (cycles, draws) = self.programs.get(&(content, pc))?;
        draws.then_some(*cycles)
    }

    /// A program of vector unit 1 ran.
    pub fn ran(&mut self, code: &[u8], pc: u32, cycles: u32) {
        if self.chosen {
            if self.programs.len() > MOST_PROGRAMS {
                self.programs.clear();
            }
            let key = (self.content(code), pc);
            self.programs.insert(key, (cycles, self.packets > 0));
        }
        self.packets = 0;
    }

    fn content(&mut self, code: &[u8]) -> u64 {
        *self.content.get_or_insert_with(|| sum(code))
    }

    /// Vector unit 1 hands a packet over.
    pub fn packet(&mut self) {
        self.packets += 1;
    }

    /// Vector unit 1 has other programs.
    pub fn programs_changed(&mut self) {
        self.content = None;
    }
}

impl Gs {
    /// Watches how a picture begins.
    pub(super) fn watch(&mut self, shape: Shape, [a, b, _]: &[Corner; 3], cut: [i32; 4]) {
        const TEXTURED: u32 = 1 << 4;
        const BLENDED: u32 = 1 << 6;
        let Some(emptied) = self.low.emptied else {
            return;
        };
        let attributes = self.attributes();
        let context = self.reg.context[attributes as usize >> 9 & 1];
        if self.low.drawn != Some(bits(context.frame, 0, 9)) {
            return;
        }
        let tests = context.test as u32;
        // Neither alpha nor depth decides.
        let certain = tests & 1 == 0 && tests >> 14 & 1 == 0 && bits(context.test, 17, 2) == 1;
        let empties = shape == Shape::Sprite && attributes & (TEXTURED | BLENDED) == 0 && certain;
        if !empties {
            self.low.emptied = None;
            return;
        }
        let across = |from: i32, to: i32, low: i32, high: i32| {
            let (from, to) = (from.min(to), from.max(to));
            let (from, to) = (((from + 15) >> 4).max(low), ((to + 15) >> 4).min(high + 1));
            (to - from).max(0) as u64
        };
        let pixels = across(a.x, b.x, cut[0], cut[2]) * across(a.y, b.y, cut[1], cut[3]);
        self.low.emptied = Some(emptied + pixels);
        self.low.begins_empty |= emptied + pixels >= self.low.pixels;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gs::scene::Circuit;

    fn show(page: u32) -> Show {
        let circuit = Circuit {
            base: page * 32,
            size: [512, 416],
            ..Circuit::default()
        };
        Show {
            circuits: [circuit, Circuit::default()],
            ..Show::default()
        }
    }

    /// Two buffers in turn; which pictures were left out, and whether each was shown.
    fn play(low: &mut Low, pictures: usize, took: f64, empty: bool) -> Vec<bool> {
        let mut left_out = Vec::new();
        for i in 0..pictures {
            let page = [0, 0x68][i % 2];
            low.took(took, 1.0);
            let out = low.draws_to(page);
            left_out.push(out);
            low.begins_empty = empty;
            assert_eq!(
                low.shows(&show(page)),
                !out,
                "a missing picture is not shown"
            );
        }
        left_out
    }

    fn chosen() -> Low {
        let mut low = Low::default();
        low.choose(true);
        low
    }

    #[test]
    fn a_computer_that_keeps_up_draws_every_picture() {
        assert!(!play(&mut chosen(), 30, 0.8, true).contains(&true));
        // Just fast enough is too slow with an app and its sound around it.
        assert!(play(&mut chosen(), 30, 0.95, true).contains(&true));
    }

    #[test]
    fn a_slow_one_leaves_out_every_other_picture_at_most() {
        let left_out = play(&mut chosen(), 40, 1.5, true);
        assert!(left_out[10..].windows(2).all(|two| two[0] != two[1]));
        let a_little = play(&mut chosen(), 40, 1.05, true);
        let count = a_little.iter().filter(|out| **out).count();
        assert!((3..=20).contains(&count), "{count}");
        assert!(a_little.windows(2).all(|two| two != [true, true]));
    }

    #[test]
    fn nothing_is_left_out_unless_chosen_or_where_a_picture_goes_on() {
        assert!(!play(&mut Low::default(), 30, 2.0, true).contains(&true));
        assert!(!play(&mut chosen(), 30, 2.0, false).contains(&true));
        let mut one_buffer = chosen();
        for _ in 0..30 {
            one_buffer.took(2.0, 1.0);
            assert!(!one_buffer.draws_to(0) && one_buffer.shows(&show(0)));
            one_buffer.begins_empty = true;
        }
    }

    #[test]
    fn only_programs_that_draw_are_left_out() {
        let mut low = chosen();
        let code = [1; 64];
        low.packet();
        low.ran(&code, 8, 500);
        low.ran(&code, 16, 40);
        assert_eq!(low.instead_of(&code, 8), None, "the picture is drawn");
        low.now = true;
        let instead = [8, 16, 24].map(|pc| low.instead_of(&code, pc));
        assert_eq!(instead, [Some(500), None, None]);
        low.programs_changed();
        assert_eq!(low.instead_of(&[2; 64], 8), None, "another program");
        low.programs_changed();
        assert_eq!(low.instead_of(&code, 8), Some(500), "the old one again");
    }
}

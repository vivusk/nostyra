//! Players, missiles and the ball: a counter each that runs along with the beam.
//!
//! The counter goes round once per line of 160 pixels. At certain counts it starts a copy,
//! which shows some pixels later. The chip knows no position: an object is where its counter
//! happens to be, and moves when the counter gets more or fewer clocks than the beam.

use super::line_bits::{LineBits, WIDTH};

/// The count that starts an object's first copy, and those that start the others.
const FIRST: u8 = 155;
const CLOSE: u8 = 11;
const MEDIUM: u8 = 27;
const WIDE: u8 = 59;

/// No copy is on its way.
pub const IDLE: i8 = i8::MAX;

/// Which copies each NUSIZ setting starts.
const fn starts(copies: usize, count: u8) -> bool {
    match count {
        FIRST => true,
        CLOSE => matches!(copies, 1 | 3),
        MEDIUM => matches!(copies, 2 | 3 | 6),
        WIDE => matches!(copies, 4 | 6),
        _ => false,
    }
}

/// Clocks from each count to the next one that starts a copy, 1 to 160.
static TO_START: [[u8; WIDTH]; 8] = {
    let mut table = [[0; WIDTH]; 8];
    let mut copies = 0;
    while copies < 8 {
        let mut count = 0;
        while count < WIDTH {
            let mut clocks = 1;
            while !starts(copies, ((count + clocks) % WIDTH) as u8) {
                clocks += 1;
            }
            table[copies][count] = clocks as u8;
            count += 1;
        }
        copies += 1;
    }
    table
};

/// What a copy looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    /// Bit n: whether pixel n of a copy shows. Those of wide players begin with an empty one.
    pub pixels: u64,
    /// Pixels in a copy, and clocks from its start to its first pixel.
    pub length: u8,
    pub delay: u8,
    /// NUSIZ setting.
    pub copies: u8,
    /// Pixels for each bit of the graphics: 1, 2 or 4. Always 1 for missiles and the ball.
    pub width: u8,
}

impl Shape {
    /// The pixel in the middle of a player, where a missile that is locked to it goes.
    pub fn middle(&self) -> u8 {
        match self.width {
            1 => 4,
            2 => 7,
            _ => 11,
        }
    }

    /// The bit of the graphics that pixel `scan` of a copy shows; -1 before the first.
    pub(super) fn bit(&self, scan: i8) -> i8 {
        if scan < 0 {
            -1
        } else {
            (scan - i8::from(self.width > 1)) >> self.width.ilog2()
        }
    }
}

/// Where an object is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub count: u8,
    /// The pixel of the copy that is being shown, negative while it is about to begin.
    pub scan: i8,
    /// How many bits of the graphics the copy is ahead, after its width changed.
    pub skew: i8,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            count: 0,
            scan: IDLE,
            skew: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Player,
    Missile,
    Ball,
}

/// An object during one line.
#[derive(Clone, Copy, Debug, Default)]
pub struct Object {
    pub place: Place,
    pub shape: Shape,
    kind: Kind,
    /// Pixels around which HMOVE clocks this object while the beam is on.
    pub disturbed: LineBits,
    /// Pixels before this one are in `bits`; `place` is where the object is at this one.
    pub from: u8,
    pub bits: LineBits,
    /// The last whole line: from where, what it looked like, and what came of it.
    known: Option<(Place, Shape, u8)>,
    known_bits: LineBits,
    known_end: Place,
}

impl Object {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    /// Extra clocks while nothing is shown.
    #[inline]
    pub fn clock(&mut self, clocks: u32) {
        let mut hidden = LineBits::NONE;
        let shape = Shape {
            pixels: 0,
            ..self.shape
        };
        run(&mut self.place, &shape, 0, clocks, &mut hidden);
    }

    /// Settles the pixels before `to`.
    #[inline(always)]
    pub fn show_until(&mut self, to: u32) {
        let from = u32::from(self.from);
        if from >= to {
            return;
        }
        self.from = to as u8;
        if !self.disturbed.is_empty() {
            self.run_disturbed(from, to);
            return;
        }
        if to == WIDTH as u32 && self.bits.is_empty() {
            let key = Some((self.place, self.shape, from as u8));
            if self.known != key {
                self.known = key;
                self.known_bits = LineBits::NONE;
                run(&mut self.place, &self.shape, from, to, &mut self.known_bits);
                self.known_end = self.place;
            }
            self.place = self.known_end;
            self.bits = self.known_bits;
            return;
        }
        run(&mut self.place, &self.shape, from, to, &mut self.bits);
    }

    /// HMOVE's clocks come at every fourth pixel. The usual clock hides them, but where one
    /// comes right before a missile or the ball, that shows sooner or not at all. Some games
    /// draw stars that way.
    #[cold]
    fn run_disturbed(&mut self, from: u32, to: u32) {
        let (sooner, never) = match self.kind {
            Kind::Player => (4, 4),
            Kind::Missile => (3, 2),
            Kind::Ball => (0, 3),
        };
        for x in from..to {
            let shape = &self.shape;
            if self.place.scan == 0 && self.disturbed.meets(LineBits::range(x, x + 1)) {
                if x & 3 == never {
                    self.place.scan = IDLE;
                } else if x & 3 == sooner && shape.length <= 2 {
                    self.bits
                        .put(x.saturating_sub(1), shape.pixels | shape.pixels << 1 & 3);
                    self.place.scan = IDLE;
                }
            }
            run(&mut self.place, shape, x, x + 1, &mut self.bits);
        }
    }

    /// The object looks different from pixel `x` on.
    #[inline(always)]
    pub fn reshape(&mut self, x: u32, shape: Shape) {
        if self.shape != shape {
            self.show_until(x);
            if self.shape.copies != shape.copies && self.kind == Kind::Player {
                self.restart(shape.copies);
            }
            if self.shape.width != shape.width && self.place.scan != IDLE {
                // A copy on its way goes on with the bit it is at.
                let scan = self.place.scan;
                self.place.skew += self.shape.bit(scan) - shape.bit(scan);
            }
            self.shape = shape;
        }
    }

    /// Other counts start copies from now on. That comes in time to start a player's copy at
    /// the current count, and to stop one that started now or a clock ago.
    fn restart(&mut self, copies: u8) {
        let delay = self.shape.delay as i8;
        let count = self.place.count;
        if starts(copies.into(), count) {
            self.place.scan = -delay;
            self.place.skew = 0;
        } else if self.place.scan == -delay && count != FIRST
            || self.place.scan == 1 - delay
                && count != FIRST + 1
                && !starts(copies.into(), count.wrapping_sub(1))
        {
            self.place.scan = IDLE;
        }
    }

    /// The program strobes the object's reset, `early` clocks before pixel `x`. The first copy
    /// does not start now, but when the count comes round; only the ball does. A copy that is
    /// about to begin starts over. One that is being shown goes on, except that a missile
    /// begins its current group of four pixels again.
    pub fn reset(&mut self, x: u32, early: i32) {
        let kind = self.kind;
        self.show_until(x);
        // The count stands still while the beam is off, but for the last clocks before.
        let early = early.clamp(0, 2) as i8;
        let delay = self.shape.delay as i8;
        self.place.count = FIRST + early as u8;
        // Players take the last clocks before their first pixel for themselves.
        if kind == Kind::Ball || self.place.scan < 4 - delay {
            self.place.scan = early - delay;
            self.place.skew = 0;
        } else if kind == Kind::Missile && self.place.scan != IDLE {
            let scan = match self.shape.length {
                1 => self.place.scan,
                2 => 1,
                4 => 0,
                _ => self.place.scan & 4,
            };
            self.place.scan = scan + early;
            if self.place.scan >= self.shape.length as i8 {
                self.place.scan = IDLE;
            }
        }
    }

    /// Begins a line whose first pixel that can show an object is `from`.
    #[inline(always)]
    pub fn begin_line(&mut self, from: u8) {
        self.from = from;
        self.bits = LineBits::NONE;
        self.disturbed = LineBits::NONE;
    }
}

/// Lets an object count from pixel `x` to `end` and notes what it shows.
fn run(place: &mut Place, shape: &Shape, mut x: u32, end: u32, bits: &mut LineBits) {
    let to_start = &TO_START[usize::from(shape.copies & 7)];
    while x < end {
        let next = u32::from(to_start[usize::from(place.count)]);
        let mut clocks = next.min(end - x);
        if place.scan != IDLE {
            // Pixels that a change of width skipped, or shows again.
            let ahead = i32::from(place.skew) * i32::from(shape.width);
            let length = i32::from(shape.length) - ahead;
            let scan = i32::from(place.scan);
            clocks = clocks.min((length - scan).max(1) as u32);
            if shape.pixels != 0 {
                let hidden = (-scan).max(0) as u32;
                if clocks > hidden {
                    let first = scan.max(0) + ahead;
                    let pixels = if first >= 0 {
                        shape.pixels >> (first as u32 & 63)
                    } else {
                        shape.pixels << (first.unsigned_abs() & 63)
                    };
                    let mask = (1u64 << (clocks - hidden).min(63)) - 1;
                    bits.put(x + hidden, pixels & mask);
                }
            }
            if scan + clocks as i32 >= length {
                place.scan = IDLE;
            } else {
                place.scan += clocks as i8;
            }
        }
        place.count = ((u32::from(place.count) + clocks) % WIDTH as u32) as u8;
        if clocks == next {
            place.scan = -(shape.delay as i8);
            place.skew = 0;
        }
        x += clocks;
    }
}

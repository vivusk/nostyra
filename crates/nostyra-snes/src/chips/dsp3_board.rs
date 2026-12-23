//! The DSP-3's board of hexagonal cells: neighbours, and the cost of reaching every cell
//! around a unit.
//!
//! Cells around the start form rings. The chip lists them as six triangles: for every
//! direction ring by ring, `ring` cells each.

use super::dsp3_tables::data_rom;
use crate::state_codec::state_fields;

/// More than the 15 rings the game uses.
const MAX_RADIUS: usize = 31;
const CELLS: usize = 3 * MAX_RADIUS * (MAX_RADIUS + 1);
/// Where the data ROM has the steps to the neighbours.
const STEPS: usize = 0x3B2;
/// The first triangle starts at neighbour 6, straight up.
const FIRST_DIRECTION: usize = 5;
pub const UNREACHABLE: u8 = 0xFF;

/// A cell of the listing.
#[derive(Clone, Copy, Default)]
pub struct Cursor {
    direction: u8,
    ring: u8,
    place: u8,
    first: u8,
    last: u8,
}

state_fields!(Cursor: direction, ring, place, first, last);

impl Cursor {
    pub fn over(first: u8, last: u8) -> Self {
        let last = last.min(MAX_RADIUS as u8);
        Self {
            // Nothing to list in an empty range.
            direction: if first > last { 6 } else { 0 },
            ring: first,
            place: 0,
            first,
            last,
        }
    }

    pub fn finished(&self) -> bool {
        self.direction >= 6 || self.ring == 0 || usize::from(self.ring) > MAX_RADIUS
    }

    pub fn advance(&mut self) {
        self.place += 1;
        if self.place >= self.ring {
            (self.place, self.ring) = (0, self.ring + 1);
            if self.ring > self.last {
                (self.ring, self.direction) = (self.first, self.direction + 1);
            }
        }
    }

    fn index(&self) -> usize {
        let around = usize::from(self.direction) * usize::from(self.ring);
        ring_start(self.ring.into()) + (around + usize::from(self.place)) % CELLS
    }
}

/// Index of a ring's first cell; ring 0 is the start itself and not stored.
fn ring_start(ring: usize) -> usize {
    3 * ring * ring.saturating_sub(1)
}

/// Index of the cell at axial coordinates (a, b), and its ring.
fn locate(mut a: i32, mut b: i32) -> (usize, usize) {
    let ring = a.abs().max(b.abs()).max((a + b).abs()) as usize;
    let mut direction = 0;
    while direction < 5 && !(a > 0 && b >= 0) {
        // A sixth of a turn back.
        (a, b) = (a + b, -a);
        direction += 1;
    }
    (ring, direction * ring + b.unsigned_abs() as usize)
}

/// Axial coordinates of a ring's cell.
fn position(ring: usize, at: usize) -> (i32, i32) {
    let place = (at % ring) as i32;
    let (mut a, mut b) = (ring as i32 - place, place);
    for _ in 0..at / ring {
        (a, b) = (-b, a + b);
    }
    (a, b)
}

pub struct Board {
    pub rom: Box<[u16; 1024]>,
    pub columns: u8,
    pub rows: u8,
    start: [u8; 2],
    costs: [u8; CELLS],
    totals: [u8; CELLS],
    /// Rings whose costs are known.
    known: u8,
}

state_fields!(Board: columns, rows, start, costs, totals, known);

impl Board {
    pub fn new() -> Self {
        Self {
            rom: data_rom(),
            columns: 0,
            rows: 0,
            start: [0; 2],
            costs: [UNREACHABLE; CELLS],
            totals: [UNREACHABLE; CELLS],
            known: 0,
        }
    }

    pub fn offset(&self, column: u8, row: u8) -> u16 {
        let cell = u16::from(self.columns) * u16::from(row) + u16::from(column);
        // The chip shifts it up and down again, which copies bit 14.
        ((cell << 1) as i16 >> 1) as u16
    }

    pub fn set_start(&mut self, column: u8, row: u8) {
        self.start = [column, row];
        self.known = 0;
    }

    /// The neighbour of a cell; the board wraps around on all sides. Odd columns sit half
    /// a cell lower.
    pub fn neighbour(&self, direction: usize, column: u8, row: u8) -> (u8, u8) {
        let at = STEPS + direction * 2;
        let (down, right) = (
            self.rom[at & 0x3FF] as i16,
            self.rom[(at + 1) & 0x3FF] as i16,
        );
        let lower = i16::from(column & 1) * (right & 1);
        let wrap = |value: i16, size: u8| {
            if value < 0 {
                value.wrapping_add(size.into())
            } else if value >= size.into() {
                value - i16::from(size)
            } else {
                value
            }
        };
        (
            wrap(right.wrapping_add(column.into()), self.columns) as u8,
            wrap(down.wrapping_add(lower + i16::from(row)), self.rows) as u8,
        )
    }

    /// The rings to ask costs for. A search from ring 0 begins anew, others continue.
    pub fn begin(&mut self, inner: u8, outer: u8) -> Cursor {
        if inner == 0 || self.known == 0 {
            self.known = 0;
            self.costs.fill(UNREACHABLE);
            self.totals.fill(UNREACHABLE);
        }
        Cursor::over(self.known.saturating_add(1), outer)
    }

    pub fn cell(&self, cursor: Cursor) -> u16 {
        let out = FIRST_DIRECTION + usize::from(cursor.direction);
        let [mut column, mut row] = self.start;
        for _ in 0..cursor.ring {
            (column, row) = self.neighbour(1 + out % 6, column, row);
        }
        for _ in 0..cursor.place {
            (column, row) = self.neighbour(1 + (out + 2) % 6, column, row);
        }
        self.offset(column, row)
    }

    pub fn set_cost(&mut self, cursor: Cursor, cost: u8) {
        self.costs[cursor.index() % CELLS] = cost;
    }

    pub fn total(&self, cursor: Cursor) -> u8 {
        self.totals[cursor.index() % CELLS]
    }

    /// Adds up the costs with two sweeps outwards. That misses some winding routes, as the
    /// chip does; the order of its sweeps was worked out from a recording of the game, and
    /// 98 % of the recorded totals match.
    pub fn find_paths(&mut self, inner: u8, outer: u8) {
        let outer = usize::from(outer).min(MAX_RADIUS);
        let rings = usize::from(inner) + 1..=outer;
        for ring in rings.clone() {
            for at in 0..6 * ring {
                self.improve(ring, at, outer, |from| from < ring);
            }
            for at in (0..6 * ring).rev() {
                self.improve(ring, at, outer, |from| from == ring);
            }
        }
        for ring in rings {
            for at in (0..6 * ring).rev() {
                self.improve(ring, at, outer, |_| true);
            }
        }
        self.known = outer as u8;
    }

    /// Enters a cell from the cheapest of its neighbours in the accepted rings.
    fn improve(&mut self, ring: usize, at: usize, outer: usize, accept: impl Fn(usize) -> bool) {
        let index = ring_start(ring) + at;
        let cost = self.costs[index];
        if cost == UNREACHABLE {
            return;
        }
        let (a, b) = position(ring, at);
        for (x, y) in [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)] {
            let (from, place) = locate(a + x, b + y);
            if from > outer || !accept(from) {
                continue;
            }
            let before = match from {
                0 => 0,
                _ => self.totals[ring_start(from) + place],
            };
            // Sums that do not fit are out of reach, too.
            self.totals[index] = self.totals[index].min(before.saturating_add(cost));
        }
    }
}

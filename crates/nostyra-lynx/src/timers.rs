//! Mikey's counters: eight timers and the four of the sound channels, which work the same.
//!
//! No counter ever counts step by step. For each it is known when it next borrows (counts
//! below zero) and how much time lies between borrows after that; counts are worked out when
//! somebody looks. A counter that is clocked by another one's borrows follows from that one's
//! times. Only writes to the registers, and counters that stop after one round, make it
//! necessary to work the times out again.

use nostyra_core_kit::state_fields;

/// A time that is never reached, with room to add to it.
pub const NEVER: i64 = i64::MAX / 4;
/// A microsecond, the shortest time between clocks, has 1 << 4 ticks.
const MICROSECOND: u32 = 4;

pub const COUNTERS: usize = 12;
/// The first of the four sound channels' counters.
pub const SOUND: usize = 8;
/// Clocks the serial port; its interrupt bit belongs to that.
pub const BAUD: usize = 4;

/// Whose borrows clock a counter in linked mode.
const PARENTS: [Option<usize>; COUNTERS] = [
    None,
    Some(11),
    Some(0),
    Some(1),
    Some(2),
    Some(3),
    None,
    Some(5),
    Some(7),
    Some(8),
    Some(9),
    Some(10),
];
const CHILDREN: [Option<usize>; COUNTERS] = [
    Some(2),
    Some(3),
    Some(4),
    Some(5),
    None,
    Some(7),
    None,
    Some(8),
    Some(9),
    Some(10),
    Some(11),
    Some(1),
];

/// Bits of the control register.
const INTERRUPT: u8 = 0x80;
const RESET_DONE: u8 = 0x40;
const RELOAD: u8 = 0x10;
const ENABLED: u8 = 0x08;
const LINKED: u8 = 7;

pub struct Counter {
    pub backup: u8,
    pub control: u8,
    /// Only valid while `next` is `NEVER`.
    count: u8,
    done: bool,
    /// Time of the next borrow.
    pub next: i64,
    /// Time between borrows after that; 0 if there is only one.
    pub period: i64,
}

state_fields!(Counter: backup, control, count, done);

impl Default for Counter {
    fn default() -> Self {
        Self {
            backup: 0,
            control: 0,
            count: 0,
            done: false,
            next: NEVER,
            period: 0,
        }
    }
}

impl Counter {
    /// For one that is not linked: 1 << this many ticks lie between two clocks.
    fn source(&self) -> Option<u32> {
        let select = self.control & 7;
        (select != LINKED).then_some(MICROSECOND + u32::from(select))
    }

    fn reloads(&self) -> bool {
        self.control & RELOAD != 0
    }

    /// A counter that does not reload stops once it is done.
    fn counts(&self) -> bool {
        self.control & ENABLED != 0 && (self.reloads() || !self.done)
    }

    fn is_linked(&self) -> bool {
        self.control & 7 == LINKED
    }

    /// Clocks between borrows, once it has borrowed. 0 stands for never again.
    fn round(&self) -> i64 {
        if self.reloads() {
            i64::from(self.backup) + 1
        } else {
            // Held in reset, "done" cannot stop it: it stays at zero and borrows all the time.
            i64::from(self.control & RESET_DONE != 0)
        }
    }

    fn borrowed(&mut self) {
        self.done = self.control & RESET_DONE == 0;
        self.count = if self.reloads() { self.backup } else { 0 };
    }

    /// When it has borrowed `borrows` times from now on.
    pub fn time_of(&self, borrows: i64) -> i64 {
        if self.next >= NEVER || self.period == 0 && borrows > 1 {
            return NEVER;
        }
        self.next
            .saturating_add((borrows - 1).saturating_mul(self.period))
            .min(NEVER)
    }

    /// Goes past all borrows up to `clock` and returns how many there were.
    #[inline]
    pub fn pass(&mut self, clock: i64) -> i64 {
        if self.next > clock {
            return 0;
        }
        self.borrowed();
        if self.period == 0 {
            self.next = NEVER;
            return 1;
        }
        let borrows = (clock - self.next) / self.period + 1;
        self.next += borrows * self.period;
        borrows
    }
}

#[derive(Default)]
pub struct Timers {
    pub counters: [Counter; COUNTERS],
}

state_fields!(Timers: counters);

impl Timers {
    /// The counter's value at `clock`, before which all borrows have been passed.
    pub fn count(&self, index: usize, clock: i64) -> u8 {
        let counter = &self.counters[index];
        if counter.next >= NEVER {
            return counter.count;
        }
        let clocks = match counter.source() {
            Some(source) => (counter.next >> source) - (clock >> source),
            None => {
                let parent = &self.counters[PARENTS[index].unwrap_or(index)];
                if parent.period == 0 {
                    1
                } else {
                    (counter.next - parent.next) / parent.period + 1
                }
            }
        };
        (clocks - 1).clamp(0, 255) as u8
    }

    /// When the value that `count` returns changes.
    pub fn next_change(&self, index: usize, clock: i64) -> i64 {
        let counter = &self.counters[index];
        if counter.next >= NEVER {
            return NEVER;
        }
        match counter.source() {
            Some(source) => ((clock >> source) + 1) << source,
            None => self.counters[PARENTS[index].unwrap_or(index)].next,
        }
    }

    /// The level of the signal that clocks the counter, which counts when it rises, and when
    /// that changes. Borrows of other counters are too short to be seen.
    pub fn source_level(&self, index: usize, clock: i64) -> (bool, i64) {
        let counter = &self.counters[index];
        match counter.source() {
            Some(source) if counter.control & ENABLED != 0 => {
                let half = source - 1;
                let halves = clock >> half;
                let change = if source == MICROSECOND {
                    // Always the same part of it, as accesses take whole microseconds.
                    NEVER
                } else {
                    (halves + 1) << half
                };
                (halves & 1 == 0, change)
            }
            _ => (false, NEVER),
        }
    }

    pub fn is_done(&self, index: usize) -> bool {
        self.counters[index].done
    }

    /// A borrow of this counter is something the machine has to react to in time.
    pub fn is_watched(&self, index: usize) -> bool {
        let counter = &self.counters[index];
        counter.control & INTERRUPT != 0 && index < SOUND && index != BAUD
            // Its child stops with it, or has got only one more clock.
            || counter.period == 0
                && counter.next < NEVER
                && CHILDREN[index].is_some_and(|child| self.counters[child].is_linked())
    }

    /// The interrupt bit that a borrow sets.
    pub fn interrupt(&self, index: usize) -> u8 {
        if self.counters[index].control & INTERRUPT != 0 && index < SOUND && index != BAUD {
            1 << index
        } else {
            0
        }
    }

    /// Writes down the counts at `clock`, up to which all borrows have been passed. After
    /// this the registers may change; `start` works the times out again.
    pub fn stop(&mut self, clock: i64) {
        let counts: [u8; COUNTERS] = std::array::from_fn(|index| self.count(index, clock));
        for (counter, count) in self.counters.iter_mut().zip(counts) {
            counter.count = count;
        }
    }

    pub fn start(&mut self, clock: i64) {
        for counter in &mut self.counters {
            counter.next = NEVER;
            counter.period = 0;
        }
        for root in 0..COUNTERS {
            let counter = &mut self.counters[root];
            let Some(source) = counter.source() else {
                continue;
            };
            if counter.counts() {
                let clocks = i64::from(counter.count) + 1;
                counter.next = ((clock >> source) + clocks) << source;
                counter.period = counter.round() << source;
            }
            self.start_children(root);
        }
    }

    /// Times of the linked counters behind `parent`. The links form a ring, but one without
    /// a source stands still, and the walk ends where it began at the latest.
    fn start_children(&mut self, mut parent: usize) {
        while let Some(child) = CHILDREN[parent] {
            let (next, period) = (self.counters[parent].next, self.counters[parent].period);
            let counter = &mut self.counters[child];
            if !counter.is_linked() {
                return;
            }
            if next < NEVER && counter.counts() {
                if period != 0 {
                    // Eight counters in a row can take longer than there are numbers.
                    let wait = i64::from(counter.count).saturating_mul(period);
                    counter.next = next.saturating_add(wait).min(NEVER);
                    counter.period = counter.round().saturating_mul(period).min(NEVER);
                } else if counter.count == 0 {
                    counter.next = next;
                }
            }
            parent = child;
        }
    }

    /// The counters, as bits, that borrow until `clock` and then stand still.
    #[inline]
    pub fn last_borrows(&self, clock: i64) -> u16 {
        self.counters
            .iter()
            .enumerate()
            .filter(|(_, counter)| counter.next <= clock && counter.period == 0)
            .fold(0, |bits, (index, _)| bits | 1 << index)
    }

    /// `parents` borrowed for the only time, which clocks those behind them once. Times say
    /// nothing about that, except if such a counter borrowed as well: then it is one of
    /// `parents`. Between `stop` and `start`.
    pub fn clock_children_once(&mut self, parents: u16) {
        for (parent, child) in CHILDREN.iter().enumerate() {
            let Some(child) = *child else { continue };
            let counter = &mut self.counters[child];
            if parents & 1 << parent != 0
                && parents & 1 << child == 0
                && counter.is_linked()
                && counter.counts()
            {
                counter.count = counter.count.saturating_sub(1);
            }
        }
    }

    /// One clock by hand, which counters take even while they are off. Returns the counters
    /// that borrowed, as bits. Between `stop` and `start`.
    pub fn clock_by_hand(&mut self, index: usize) -> u16 {
        let (mut index, mut borrowed) = (index, 0);
        for _ in 0..COUNTERS {
            let counter = &mut self.counters[index];
            if counter.count > 0 {
                counter.count -= 1;
                break;
            }
            counter.borrowed();
            borrowed |= 1 << index;
            match CHILDREN[index] {
                Some(child)
                    if self.counters[child].is_linked() && self.counters[child].counts() =>
                {
                    index = child;
                }
                _ => break,
            }
        }
        borrowed
    }

    /// Register writes, between `stop` and `start`.
    pub fn set_control(&mut self, index: usize, value: u8) {
        let counter = &mut self.counters[index];
        counter.control = value;
        counter.done &= value & RESET_DONE == 0;
    }

    pub fn set_count(&mut self, index: usize, value: u8) {
        self.counters[index].count = value;
    }

    pub fn set_done(&mut self, index: usize, done: bool) {
        let counter = &mut self.counters[index];
        counter.done = done && counter.control & RESET_DONE == 0;
    }
}

//! The counters against a model that counts step by step.

use crate::test_programs::{seeds, Random};
use crate::timers::{Timers, COUNTERS};

/// Ticks in the shortest time between clocks.
const STEP: i64 = 16;

#[derive(Clone, Copy, Default)]
struct Slow {
    backup: u8,
    control: u8,
    count: u8,
    done: bool,
    borrows: u32,
}

impl Slow {
    /// Takes a clock and tells whether it borrowed.
    fn clock(&mut self) -> bool {
        let reload = self.control & 0x10 != 0;
        if self.control & 0x08 == 0 || self.done && !reload {
            return false;
        }
        if self.count > 0 {
            self.count -= 1;
            return false;
        }
        self.count = if reload { self.backup } else { 0 };
        self.done = self.control & 0x40 == 0;
        self.borrows += 1;
        true
    }
}

/// Timers 0, 2, 4 and 1, 3, 5, 7, the sound channels 0 to 3, and timer 1 again.
fn child(index: usize) -> Option<usize> {
    match index {
        4 | 6 => None,
        7 => Some(8),
        11 => Some(1),
        8..=10 => Some(index + 1),
        _ => Some(index + 2),
    }
}

fn step(counters: &mut [Slow; COUNTERS], clock: i64) {
    for root in 0..COUNTERS {
        let source = counters[root].control & 7;
        if source == 7 || clock % (STEP << source) != 0 {
            continue;
        }
        let mut index = root;
        while counters[index].clock() {
            match child(index) {
                Some(next) if counters[next].control & 7 == 7 => index = next,
                _ => break,
            }
        }
    }
}

/// What the bus does with the counters.
fn pass(timers: &mut Timers, clock: i64, borrows: &mut [i64; COUNTERS]) {
    let last = timers.last_borrows(clock);
    for (counter, borrows) in timers.counters.iter_mut().zip(borrows) {
        *borrows += counter.pass(clock);
    }
    if last != 0 {
        timers.stop(clock);
        timers.clock_children_once(last);
        timers.start(clock);
    }
}

fn check(seed: u32) {
    let mut random = Random(seed.wrapping_mul(977) + 5);
    let mut timers = Timers::default();
    let mut slow = [Slow::default(); COUNTERS];
    let mut borrows = [0; COUNTERS];
    let mut clock = STEP;
    timers.start(clock);
    for _ in 0..60 {
        timers.stop(clock);
        for _ in 0..random.below(4) {
            let index = random.below(COUNTERS as u32) as usize;
            let small = if random.chance(2) { 7 } else { 0xFF };
            let value = random.byte() & small;
            match random.below(4) {
                0 => {
                    timers.counters[index].backup = value;
                    slow[index].backup = value;
                }
                1 => {
                    timers.set_count(index, value);
                    slow[index].count = value;
                }
                _ => {
                    let linked = if random.chance(2) { 7 } else { 0 };
                    let value = random.byte() & 0x7F | linked | 0x08;
                    timers.set_control(index, value);
                    slow[index].control = value;
                    slow[index].done &= value & 0x40 == 0;
                }
            }
        }
        timers.start(clock);
        let end = clock + STEP * i64::from(1 + random.below(2000));
        while clock < end {
            // Those that the machine has to react to in time.
            let watched = (0..COUNTERS)
                .filter(|&index| timers.is_watched(index))
                .map(|index| timers.counters[index].next);
            let next = watched.min().unwrap_or(end).min(end);
            while clock < next {
                clock += STEP;
                step(&mut slow, clock);
            }
            pass(&mut timers, clock, &mut borrows);
        }
        for (index, slow) in slow.iter().enumerate() {
            let found = (
                timers.count(index, clock),
                timers.is_done(index),
                borrows[index],
            );
            let expected = (slow.count, slow.done, i64::from(slow.borrows));
            assert_eq!(found, expected, "seed {seed}, counter {index} at {clock}");
        }
    }
}

#[test]
fn counters_agree_with_counting() {
    (0..seeds(150)).for_each(check);
}

//! Finds loops in which a program only waits, so that nobody has to run them.
//!
//! Now and then this remembers the registers at a jump back. If the program comes there again
//! soon and hardly anything has changed, `walk.rs` finds out whether it will go on like that
//! until the next event. All that is skipped are rounds whose results are known: where, when
//! and how often this looks has no influence on the machine.

use crate::bus::Bus;
use crate::cpu::Cpu;
use crate::memory::Memory;
use crate::walk::{value_mut, values, Assumed, Start, Stop, Walk, VALUES};

/// The longest round that is worth it, in half cycles.
const LONGEST: u64 = 40_000;
/// Time without looking after a loop that was none.
const PAUSES: std::ops::RangeInclusive<u64> = 10_000..=320_000;
/// Where translated code runs, the interpreter that looks for loops is the slow way: it gets a
/// small part of the time. So it finds short rounds soon, and long ones after some pauses.
const PAUSES_PER_LOOK: u64 = 16;
/// The same for each instruction that was looked at in vain, so that all this takes only a small
/// part of a computer's time.
const PAUSE_PER_INSTRUCTION: u64 = 400;
const LONGEST_PAUSE: u64 = 3_000_000;
/// Less than this is not worth skipping.
const LEAST: u64 = 300;
/// More changes than this are no waiting.
const MOST_CHANGES: usize = 6;

/// Registers at a jump.
struct Anchor {
    at: usize,
    time: u64,
    values: [u32; VALUES],
    has_come_back: bool,
}

pub struct Watch {
    /// Jumps back are looked at from this time on.
    pub look_at: u64,
    pub is_off: bool,
    /// The main loop runs only to look: it leaves as soon as that is done.
    pub is_only_look: bool,
    pause: u64,
    anchor: Option<Anchor>,
    /// Instructions that were looked at for the present anchor.
    spent: u64,
}

impl Watch {
    pub fn new() -> Self {
        Self {
            look_at: 0,
            is_off: false,
            is_only_look: false,
            pause: *PAUSES.start(),
            anchor: None,
            spent: 0,
        }
    }

    /// The clock has been set.
    pub fn forget(&mut self) {
        (self.look_at, self.pause, self.anchor) = (0, *PAUSES.start(), None);
    }

    /// The longest round that is looked for now.
    fn longest(&self) -> u64 {
        if self.is_only_look {
            (self.pause / PAUSES_PER_LOOK).min(LONGEST)
        } else {
            LONGEST
        }
    }

    /// A loop has waited, and may do so again soon.
    fn succeed(&mut self, period: u64) {
        self.anchor = None;
        self.pause = *PAUSES.start();
        if self.is_only_look {
            let enough = 2 * period * PAUSES_PER_LOOK;
            self.pause = self.pause.max(enough);
        }
    }

    fn give_up(&mut self, time: u64) {
        self.anchor = None;
        self.look_at = if self.is_off {
            u64::MAX
        } else {
            time + self.pause
        };
        let longest = if self.is_only_look {
            LONGEST * PAUSES_PER_LOOK
        } else {
            *PAUSES.end()
        };
        self.pause = (2 * self.pause).min(longest);
    }
}

/// The program jumps back at `start.from`. Gives the time at which it does so for the last
/// time before something can happen, and changes what changes until then.
#[inline(never)]
pub fn look(cpu: &mut Cpu, t: u32, mut memory: Memory<'_>, bus: &mut Bus, start: Start) -> u64 {
    let time = start.time;
    let watch = &mut bus.watch;
    let longest = watch.longest();
    let Some(anchor) = &mut watch.anchor else {
        if watch.is_off {
            watch.look_at = u64::MAX;
            return time;
        }
        watch.anchor = Some(Anchor {
            at: start.from,
            time,
            values: values(cpu, t),
            has_come_back: false,
        });
        return time;
    };
    let period = time.wrapping_sub(anchor.time);
    if !(1..=longest).contains(&period) {
        watch.give_up(time);
        return time;
    }
    if anchor.at != start.from {
        return time;
    }
    let values = values(cpu, t);
    let steps: [u32; VALUES] = std::array::from_fn(|i| values[i].wrapping_sub(anchor.values[i]));
    let changes = steps.iter().filter(|&&step| step != 0).count();
    // A loop inside of the one that waits comes round more often: wait for the whole.
    let is_new = !std::mem::replace(&mut anchor.has_come_back, true);
    if changes != 0 && !(is_new && changes <= MOST_CHANGES) {
        return time;
    }
    if that_fit(bus.next_event - time, period) * period < LEAST {
        // The next event is too near to say anything about this loop.
        bus.watch.anchor = None;
        return time;
    }
    bus.watch.spent = 0;
    match find_rounds(cpu, t, &mut memory, bus, &start, steps, period) {
        Some((rounds, period, assumed)) => {
            go_on(cpu, &mut memory, &assumed, rounds);
            bus.count_waiting(rounds * period);
            bus.watch.succeed(period);
            time + rounds * period
        }
        None => {
            let watch = &mut bus.watch;
            let pause = (watch.spent * PAUSE_PER_INSTRUCTION).min(LONGEST_PAUSE);
            if changes == 0 {
                watch.give_up(time);
            }
            watch.look_at = watch.look_at.max(time + pause);
            time
        }
    }
}

/// Rounds that can be skipped before an event. One more has to fit in: it writes what is only
/// known roughly.
fn that_fit(left: u64, period: u64) -> u64 {
    ((left - 1) / period).saturating_sub(1)
}

/// How many rounds can be skipped, and how long each of them is.
fn find_rounds(
    cpu: &Cpu,
    t: u32,
    memory: &mut Memory<'_>,
    bus: &mut Bus,
    start: &Start,
    steps: [u32; VALUES],
    period: u64,
) -> Option<(u64, u64, Assumed)> {
    let left = bus.next_event - start.time;
    let mut assumed = Assumed {
        steps,
        cells: Vec::new(),
        rounds: that_fit(left, period),
        period,
    };
    for _ in 0..16 {
        if assumed.rounds * assumed.period < LEAST {
            return None;
        }
        let mut walk = Walk::new(cpu, t, start, &assumed);
        let result = walk.run(memory, bus, start, &assumed);
        bus.watch.spent += u64::from(walk.count);
        match result {
            Ok(()) => return Some((assumed.rounds, assumed.period, assumed)),
            Err(Stop::Never) => return None,
            Err(Stop::Fewer(rounds)) => assumed.rounds = rounds.min(assumed.rounds - 1),
            Err(Stop::Steps(i, step)) => assumed.steps[i] = step,
            Err(Stop::Moves(place, step)) => {
                let known = assumed.cells.iter_mut().find(|cell| cell.0 == place);
                match known {
                    Some(cell) => cell.1 = step,
                    None => assumed.cells.push((place, step)),
                }
            }
            Err(Stop::Takes(period)) => {
                assumed.period = period;
                assumed.rounds = assumed.rounds.min(that_fit(left, period));
            }
        }
    }
    None
}

/// What the rounds change.
fn go_on(cpu: &mut Cpu, memory: &mut Memory<'_>, assumed: &Assumed, rounds: u64) {
    let change = |step: u32| step.wrapping_mul(rounds as u32);
    for (i, &step) in assumed.steps.iter().enumerate() {
        if let (true, Some(value)) = (step != 0, value_mut(cpu, i)) {
            *value = value.wrapping_add(change(step));
        }
    }
    for &(place, step) in &assumed.cells {
        let value = memory.read32(place).wrapping_add(change(step));
        // No code can be there: see `walk.rs`.
        memory.write32(place, value);
    }
}

#[cfg(test)]
#[path = "wait_tests.rs"]
mod tests;

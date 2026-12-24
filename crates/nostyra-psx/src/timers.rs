//! The three timers.
//!
//! A timer is brought up to date only when somebody looks at it, or when it has an interrupt
//! to raise.

use nostyra_core_kit::state_fields;

use crate::beam::Beam;

mod mode {
    pub const SYNC: u32 = 1;
    pub const RESET_AT_TARGET: u32 = 1 << 3;
    pub const TARGET_INTERRUPT: u32 = 1 << 4;
    pub const WRAP_INTERRUPT: u32 = 1 << 5;
    pub const REPEAT: u32 = 1 << 6;
    pub const TOGGLE: u32 = 1 << 7;
    pub const NOT_REQUESTED: u32 = 1 << 10;
    pub const REACHED_TARGET: u32 = 1 << 11;
    pub const REACHED_END: u32 = 1 << 12;
}

/// An interrupt that comes over and over again is looked for only this often.
const SHORTEST_WAIT: u64 = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Clock,
    Eighth,
    Dots,
    Blanks,
}

#[derive(Default, Clone, Copy)]
pub struct Timer {
    counter: u32,
    mode: u32,
    target: u32,
    /// The counter stays as it is for one more tick.
    holds: bool,
    /// An interrupt was raised that only comes once.
    is_spent: bool,
    /// For synchronisation: the blank that the timer waited for is over.
    is_released: bool,
    /// Tick count of the source when the counter was right.
    ticks: u64,
    /// When the blank signal changes next, if the timer follows it.
    edge: u64,
}
state_fields!(Timer: counter, mode, target, holds, is_spent, is_released, ticks, edge);

const NEVER: u64 = u64::MAX;

impl Timer {
    fn source(&self, index: usize) -> Source {
        match index {
            0 if self.mode & 1 << 8 != 0 => Source::Dots,
            1 if self.mode & 1 << 8 != 0 => Source::Blanks,
            2 if self.mode & 1 << 9 != 0 => Source::Eighth,
            _ => Source::Clock,
        }
    }

    fn follows_blanks(&self, index: usize) -> bool {
        index < 2 && self.mode & mode::SYNC != 0 && !self.is_released
    }

    /// Whether the counter stands still.
    fn is_paused(&self, index: usize, beam: &Beam, now: u64) -> bool {
        if self.mode & mode::SYNC == 0 {
            return false;
        }
        let way = self.mode >> 1 & 3;
        if index == 2 {
            return way == 0 || way == 3;
        }
        let blank = || {
            if index == 0 {
                beam.in_horizontal_blank(now)
            } else {
                beam.in_vertical_blank(beam.position(now).0)
            }
        };
        match way {
            0 => blank(),
            1 => false,
            2 => !blank(),
            _ => !self.is_released,
        }
    }

    /// Lets ticks pass. Returns how often an interrupt condition came true.
    fn count(&mut self, mut ticks: u64, exact: bool) -> u64 {
        let resets = self.mode & mode::RESET_AT_TARGET != 0;
        let mut hits = 0;
        while ticks > 0 {
            if self.holds {
                self.holds = false;
                ticks -= 1;
                continue;
            }
            let at_target = resets && self.counter == self.target;
            if at_target || self.counter == 0xFFFF {
                // Rounds that are all alike are taken at once.
                if at_target {
                    let round = u64::from(self.target) + 2;
                    let rounds = (ticks / round).saturating_sub(1);
                    ticks -= rounds * round;
                    if self.mode & mode::TARGET_INTERRUPT != 0 {
                        hits += rounds;
                    }
                }
                self.counter = 0;
                self.holds = at_target;
                ticks -= 1;
                if self.target == 0 {
                    hits += self.reach_target();
                }
                continue;
            }
            let stop = if self.counter < self.target {
                self.target
            } else {
                0xFFFF
            };
            let step = ticks.min(u64::from(stop - self.counter));
            self.counter += step as u32;
            ticks -= step;
            if self.counter == self.target && step > 0 {
                hits += self.reach_target();
                if resets && !exact {
                    // Slow sources: the counter is 0 again long before the next tick.
                    if self.target > 0 {
                        let rounds = ticks / u64::from(self.target);
                        ticks %= u64::from(self.target);
                        if self.mode & mode::TARGET_INTERRUPT != 0 {
                            hits += rounds;
                        }
                    }
                    self.counter = 0;
                }
            }
            if self.counter == 0xFFFF && step > 0 {
                self.mode |= mode::REACHED_END;
                if self.mode & mode::WRAP_INTERRUPT != 0
                    && (self.target != 0xFFFF || self.mode & mode::TARGET_INTERRUPT == 0)
                {
                    hits += 1;
                }
            }
        }
        hits
    }

    fn reach_target(&mut self) -> u64 {
        self.mode |= mode::REACHED_TARGET;
        u64::from(self.mode & mode::TARGET_INTERRUPT != 0)
    }

    /// Changes the request bit for interrupt conditions. True if the interrupt line fell.
    fn raise(&mut self, hits: u64) -> bool {
        if hits == 0 || self.is_spent {
            return false;
        }
        if self.mode & mode::REPEAT == 0 {
            self.is_spent = true;
        }
        if self.mode & mode::TOGGLE == 0 {
            // A short pulse.
            return true;
        }
        let hits = if self.is_spent { 1 } else { hits };
        let was_high = self.mode & mode::NOT_REQUESTED != 0;
        if hits & 1 != 0 {
            self.mode ^= mode::NOT_REQUESTED;
        }
        was_high || hits > 1
    }

    /// Ticks until the next interrupt condition.
    fn ticks_to_interrupt(&self, exact: bool) -> Option<u64> {
        if self.is_spent {
            return None;
        }
        let resets = self.mode & mode::RESET_AT_TARGET != 0;
        let (counter, target) = (u64::from(self.counter), u64::from(self.target));
        let hold = u64::from(self.holds);
        let mut next = None;
        if self.mode & mode::TARGET_INTERRUPT != 0 {
            let ticks = if counter < target {
                target - counter
            } else if resets && counter == target {
                // Past the zero that lasts twice as long.
                if exact {
                    target + 2
                } else {
                    target.max(1)
                }
            } else {
                0x1_0000 - counter + target
            };
            next = Some(ticks + hold);
        }
        if self.mode & mode::WRAP_INTERRUPT != 0
            && !(resets && counter <= target && target < 0xFFFF)
        {
            let ticks = if counter < 0xFFFF {
                0xFFFF - counter
            } else {
                0x1_0000
            } + hold;
            next = Some(next.map_or(ticks, |next: u64| next.min(ticks)));
        }
        next
    }
}

#[derive(Default)]
pub struct Timers {
    pub all: [Timer; 3],
}
state_fields!(Timers: all);

fn ticks(source: Source, beam: &Beam, now: u64) -> u64 {
    match source {
        Source::Clock => now,
        Source::Eighth => now >> 3,
        Source::Dots => beam.dots(now),
        Source::Blanks => beam.blanks(now),
    }
}

impl Timers {
    /// Brings a timer up to date. Returns whether it raised its interrupt.
    #[must_use]
    pub fn update(&mut self, index: usize, beam: &Beam, now: u64) -> bool {
        let mut interrupt = false;
        while self.all[index].follows_blanks(index) && self.all[index].edge <= now {
            let edge = self.all[index].edge;
            interrupt |= self.run_to(index, beam, edge - 1);
            self.all[index].pass_edge(index, beam, edge);
        }
        self.run_to(index, beam, now) || interrupt
    }

    fn run_to(&mut self, index: usize, beam: &Beam, now: u64) -> bool {
        let timer = &mut self.all[index];
        let source = timer.source(index);
        let ticks = ticks(source, beam, now);
        let passed = ticks.saturating_sub(timer.ticks);
        timer.ticks = ticks;
        if passed == 0 || timer.is_paused(index, beam, now) {
            return false;
        }
        let hits = timer.count(passed, source == Source::Clock);
        timer.raise(hits)
    }

    /// Starts to count from the source's present state, after either has changed.
    pub fn restart(&mut self, index: usize, beam: &Beam, now: u64) {
        let timer = &mut self.all[index];
        timer.ticks = ticks(timer.source(index), beam, now);
        timer.edge = timer.next_edge(index, beam, now);
    }

    /// When a timer needs attention.
    pub fn next(&self, index: usize, beam: &Beam, now: u64) -> u64 {
        let timer = &self.all[index];
        let edge = if timer.follows_blanks(index) {
            timer.edge
        } else {
            NEVER
        };
        if timer.is_paused(index, beam, now) {
            return edge;
        }
        let source = timer.source(index);
        let Some(wait) = timer.ticks_to_interrupt(source == Source::Clock) else {
            return edge;
        };
        let at = timer.ticks + wait;
        let time = match source {
            Source::Clock => at,
            Source::Eighth => at << 3,
            Source::Dots => beam.time_of_dot(at),
            Source::Blanks => beam.time_of_blank(at),
        };
        let earliest = if timer.mode & mode::REPEAT != 0 {
            SHORTEST_WAIT
        } else {
            1
        };
        edge.min(time.max(now + earliest))
    }

    /// Reads a register. The timer has to be up to date.
    pub fn read(&mut self, index: usize, register: u32) -> u32 {
        let timer = &mut self.all[index];
        match register {
            0 => timer.counter,
            4 => {
                let mode = timer.mode;
                timer.mode &= !(mode::REACHED_TARGET | mode::REACHED_END);
                mode
            }
            8 => timer.target,
            _ => 0,
        }
    }

    /// Writes a register. The timer has to be up to date, and restarted afterwards.
    pub fn write(&mut self, index: usize, register: u32, value: u32) {
        let timer = &mut self.all[index];
        match register {
            0 => {
                timer.counter = value & 0xFFFF;
                timer.holds = true;
            }
            4 => {
                timer.mode = value & 0x3FF | mode::NOT_REQUESTED;
                timer.counter = 0;
                timer.holds = true;
                timer.is_spent = false;
                timer.is_released = false;
            }
            8 => timer.target = value & 0xFFFF,
            _ => {}
        }
    }

    pub fn repair(&mut self, beam: &Beam, now: u64) {
        for (index, timer) in self.all.iter_mut().enumerate() {
            timer.counter &= 0xFFFF;
            timer.target &= 0xFFFF;
            timer.mode &= 0x1FFF;
            let ticks = ticks(timer.source(index), beam, now);
            timer.ticks = timer.ticks.clamp(ticks.saturating_sub(1 << 24), ticks);
            // Nobody looks at the edge otherwise, and it is an old one.
            if timer.follows_blanks(index) {
                timer.edge = timer.edge.max(now.saturating_sub(1 << 16)).max(1);
            }
        }
    }
}

impl Timer {
    /// The blank that the timer follows begins or ends.
    fn pass_edge(&mut self, index: usize, beam: &Beam, now: u64) {
        let begins = if index == 0 {
            beam.in_horizontal_blank(now)
        } else {
            beam.in_vertical_blank(beam.position(now).0)
        };
        match self.mode >> 1 & 3 {
            1 | 2 if begins => self.counter = 0,
            3 if begins => self.is_released = true,
            _ => {}
        }
        self.edge = self.next_edge(index, beam, now);
    }

    fn next_edge(&self, index: usize, beam: &Beam, now: u64) -> u64 {
        match index {
            0 => beam.next_blank_edge(now),
            1 => {
                let (line, _) = beam.position(now);
                let [visible, blank] = beam.vertical;
                let edge = if line < visible {
                    visible
                } else if line < blank {
                    blank
                } else {
                    beam.lines()
                };
                // The start of the next picture changes nothing, but the beam starts anew.
                match beam.line_start(edge.min(beam.lines())) {
                    start if start > now => start,
                    // The next picture is overdue, and starts the timer again.
                    _ => NEVER,
                }
            }
            _ => NEVER,
        }
    }
}

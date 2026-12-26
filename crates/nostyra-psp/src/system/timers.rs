//! Timers of a program. Each has a time of its own that it can set, stop and let go on, and
//! that calls a function when it comes to a certain point.

use super::{errors, object, Interrupt, Object, INTERRUPT_STACK};
use crate::clock::{MICROSECOND, NEVER};
use crate::console::Console;
use crate::cpu::reg;

/// A function is not called sooner than this, in microseconds: so it is in PPSSPP. A function
/// that lags behind would not let anybody else run.
const SOONEST: u64 = 250;

/// The numbers of a timer in its object. Times have two, the lower half first.
mod value {
    pub const IS_ON: usize = 0;
    /// When it was turned on, by the clock of the system.
    pub const BASE: usize = 1;
    /// Its own time at that moment.
    pub const BEFORE: usize = 3;
    /// When it calls the function, by its own time.
    pub const GOAL: usize = 5;
    pub const ENTRY: usize = 7;
    pub const COMMON: usize = 8;
}

fn long(timer: &Object, at: usize) -> u64 {
    u64::from(timer.values[at]) | u64::from(timer.values[at + 1]) << 32
}

fn set_long(timer: &mut Object, at: usize, value: u64) {
    timer.values[at] = value as u32;
    timer.values[at + 1] = (value >> 32) as u32;
}

/// The time of a timer when it is `now` for the system.
fn time_of(timer: &Object, now: u64) -> u64 {
    let before = long(timer, value::BEFORE);
    if timer.values[value::IS_ON] == 0 {
        return before;
    }
    before.wrapping_add(now.wrapping_sub(long(timer, value::BASE)))
}

/// What happens when its time has come.
pub fn interrupt(timer: &Object) -> Interrupt {
    Interrupt {
        entry: timer.values[value::ENTRY],
        arguments: [timer.uid, 0, 0],
        alarm: timer.uid,
    }
}

impl Console {
    fn microseconds(&self) -> u64 {
        self.clock / MICROSECOND
    }

    fn timer(&mut self, uid: u32) -> Result<&mut Object, u32> {
        let timer = self.kernel.object(object::TIMER, uid);
        timer.ok_or(errors::UNKNOWN_TIMER)
    }

    /// To be called after every change: finds out when it calls its function.
    fn wind(&mut self, uid: u32) {
        let (clock, now) = (self.clock, self.microseconds());
        let Ok(timer) = self.timer(uid) else {
            return;
        };
        timer.time = NEVER;
        if timer.values[value::IS_ON] != 0 && timer.values[value::ENTRY] != 0 {
            let left = long(timer, value::GOAL).saturating_sub(time_of(timer, now));
            let left = left.max(SOONEST).saturating_mul(MICROSECOND);
            timer.time = clock.saturating_add(left);
        }
    }

    /// The function of a timer gets what others do not: addresses of two times, when it
    /// should have been called and when it is, and a fourth argument.
    pub fn tell_timer(&mut self) {
        let (uid, now) = (self.kernel.running.alarm, self.microseconds());
        let Ok(timer) = self.timer(uid) else {
            return;
        };
        let (goal, time) = (long(timer, value::GOAL), time_of(timer, now));
        let common = timer.values[value::COMMON];
        let place = INTERRUPT_STACK - 32;
        self.write_long(place, goal);
        self.write_long(place.wrapping_add(8), time);
        self.cpu.r[reg::A0 + 1] = place;
        self.cpu.r[reg::A0 + 2] = place + 8;
        self.cpu.r[reg::A0 + 3] = common;
    }

    /// Its function has said in how many microseconds it wants to be called again.
    pub fn end_timer(&mut self, uid: u32, again: u32) {
        if let Ok(timer) = self.timer(uid) {
            if again == 0 {
                timer.values[value::ENTRY] = 0;
            } else {
                let goal = long(timer, value::GOAL).wrapping_add(again.into());
                set_long(timer, value::GOAL, goal);
            }
        }
        self.wind(uid);
    }

    /// A function that returns 64 bits.
    fn wide(&mut self, value: u64) -> u32 {
        self.cpu.r[reg::V1] = (value >> 32) as u32;
        value as u32
    }

    /// Gives a timer another time. The one that it had.
    fn set_timer(&mut self, uid: u32, time: u64) -> Result<u64, u32> {
        let now = self.microseconds();
        let timer = self.timer(uid)?;
        let old = time_of(timer, now);
        let before = long(timer, value::BEFORE);
        let before = before.wrapping_add(time.wrapping_sub(old));
        set_long(timer, value::BEFORE, before);
        self.wind(uid);
        Ok(old)
    }

    fn set_goal(&mut self, uid: u32, goal: u64, entry: u32, common: u32) -> u32 {
        let timer = match self.timer(uid) {
            Ok(timer) => timer,
            Err(error) => return error,
        };
        timer.values[value::ENTRY] = entry;
        if entry != 0 {
            set_long(timer, value::GOAL, goal);
            timer.values[value::COMMON] = common;
        }
        self.wind(uid);
        0
    }

    /// The third and the fourth argument together.
    fn long_argument(&self) -> u64 {
        u64::from(self.a(2)) | u64::from(self.a(3)) << 32
    }
}

pub fn create(c: &mut Console) -> u32 {
    let name = c.a(0);
    if name == 0 {
        return errors::ERROR;
    }
    let name = c.name(name);
    let uid = c.kernel.add(object::TIMER, name, [0]);
    uid.unwrap_or(errors::NO_MEMORY)
}

pub fn delete(c: &mut Console) -> u32 {
    let uid = c.a(0);
    c.forget_interrupts(uid);
    let timer = c.kernel.remove(object::TIMER, uid);
    timer.map_or(errors::UNKNOWN_TIMER, |_| 0)
}

/// Whether it was on already.
pub fn start(c: &mut Console) -> u32 {
    let (uid, now) = (c.a(0), c.microseconds());
    let timer = match c.timer(uid) {
        Ok(timer) => timer,
        Err(error) => return error,
    };
    if timer.values[value::IS_ON] != 0 {
        return 1;
    }
    timer.values[value::IS_ON] = 1;
    set_long(timer, value::BASE, now);
    c.wind(uid);
    0
}

/// Whether it was on.
pub fn stop(c: &mut Console) -> u32 {
    let (uid, now) = (c.a(0), c.microseconds());
    let timer = match c.timer(uid) {
        Ok(timer) => timer,
        Err(error) => return error,
    };
    if timer.values[value::IS_ON] == 0 {
        return 0;
    }
    let time = time_of(timer, now);
    set_long(timer, value::BEFORE, time);
    set_long(timer, value::BASE, 0);
    timer.values[value::IS_ON] = 0;
    c.wind(uid);
    1
}

fn read(c: &mut Console, what: fn(&Object, u64) -> u64) -> Result<u64, u32> {
    let (uid, now) = (c.a(0), c.microseconds());
    c.timer(uid).map(|timer| what(timer, now))
}

fn write_out(c: &mut Console, what: fn(&Object, u64) -> u64) -> u32 {
    match read(c, what) {
        Ok(time) => {
            c.write_long(c.a(1), time);
            0
        }
        Err(error) => error,
    }
}

pub fn base(c: &mut Console) -> u32 {
    write_out(c, |timer, _| long(timer, value::BASE))
}

pub fn wide_base(c: &mut Console) -> u32 {
    let base = read(c, |timer, _| long(timer, value::BASE));
    c.wide(base.unwrap_or(u64::MAX))
}

pub fn time(c: &mut Console) -> u32 {
    write_out(c, time_of)
}

pub fn wide_time(c: &mut Console) -> u32 {
    let time = read(c, time_of);
    c.wide(time.unwrap_or(u64::MAX))
}

/// The old time comes to where the new one was.
pub fn set_time(c: &mut Console) -> u32 {
    let (uid, at) = (c.a(0), c.a(1));
    let time = c.read_long(at);
    match c.set_timer(uid, time) {
        Ok(old) => {
            c.write_long(at, old);
            0
        }
        Err(error) => error,
    }
}

pub fn set_wide_time(c: &mut Console) -> u32 {
    let old = c.set_timer(c.a(0), c.long_argument());
    c.wide(old.unwrap_or(u64::MAX))
}

pub fn set_handler(c: &mut Console) -> u32 {
    let goal = c.read_long(c.a(1));
    c.set_goal(c.a(0), goal, c.a(2), c.a(3))
}

pub fn set_wide_handler(c: &mut Console) -> u32 {
    c.set_goal(c.a(0), c.long_argument(), c.a(4), c.a(5))
}

pub fn cancel_handler(c: &mut Console) -> u32 {
    let uid = c.a(0);
    c.forget_interrupts(uid);
    c.set_goal(uid, 0, 0, 0)
}

pub fn refer(c: &mut Console) -> u32 {
    let (uid, to, now) = (c.a(0), c.a(1), c.microseconds());
    let Some(timer) = c.kernel.object(object::TIMER, uid).copied() else {
        return errors::UNKNOWN_TIMER;
    };
    let mut told = timer;
    set_long(&mut told, value::BEFORE, time_of(&timer, now));
    let [values @ .., _] = told.values;
    c.refer(to, &timer.name, &values);
    0
}

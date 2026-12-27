//! Interrupt handlers, alarms, timers and the picture's fields.

use super::threads::{cycles, Wait};
use super::{error, Job, Side, Then};
use crate::side::cpu::{GP, V0};
use crate::side::{dma, timers, Due};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Handler {
    function: u32,
    argument: u32,
    gp: u32,
    /// For fields: which half of it, and the order.
    kind: u32,
    order: u32,
}

kept!(Handler {
    function,
    argument,
    gp,
    kind,
    order
});

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Alarm {
    number: u32,
    function: u32,
    argument: u32,
    gp: u32,
    /// The time it was meant for.
    at: u64,
}

kept!(Alarm {
    number,
    function,
    argument,
    gp,
    at
});

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct HardTimer {
    used: bool,
    function: u32,
    argument: u32,
    gp: u32,
    mode: u32,
    compare: u32,
}

kept!(HardTimer {
    used,
    function,
    argument,
    gp,
    mode,
    compare
});

/// Lines of the DMA channels have numbers from here on.
const CHANNELS: u32 = 0x20;
/// Where the channels numbered 7 and more begin.
const LATER_CHANNELS: u32 = 0x28;

const fn channel_of(line: u32) -> u32 {
    if line >= LATER_CHANNELS {
        line - LATER_CHANNELS + 7
    } else {
        line - CHANNELS
    }
}

const fn line_of(channel: u32) -> u32 {
    if channel < 7 {
        CHANNELS + channel
    } else {
        LATER_CHANNELS + channel - 7
    }
}

impl Side {
    pub(crate) fn add_handler(&mut self, line: u32, function: u32, argument: u32) -> u32 {
        let line = line as usize & 63;
        let handlers = &mut self.system.handlers;
        handlers.resize(64, None);
        if handlers[line].is_some() {
            return error::HANDLER_USED;
        }
        handlers[line] = Some(Handler {
            function,
            argument,
            gp: self.cpu.r[GP],
            kind: 0,
            order: 0,
        });
        0
    }

    pub(crate) fn remove_handler(&mut self, line: u32) -> u32 {
        let slot = self.system.handlers.get_mut(line as usize & 63);
        match slot.and_then(Option::take) {
            Some(_) => 0,
            None => error::NO_HANDLER,
        }
    }

    /// Turns a line on or off; gives whether it was on.
    pub(crate) fn listen(&mut self, line: u32, on: bool) -> bool {
        // Higher bits tell which processor's way it takes.
        let line = line & 0xFF;
        self.look = true;
        if line >= CHANNELS {
            self.listen_to_channel(channel_of(line), on);
            self.io.mask |= 1 << dma::LINE;
            return true;
        }
        let was = self.io.mask >> line & 1 != 0;
        if on {
            self.io.mask |= 1 << line;
        } else {
            self.io.mask &= !(1 << line);
        }
        was
    }

    /// Turns lines that went up into calls of their handlers.
    pub(crate) fn take_interrupts(&mut self) {
        loop {
            let due = self.io.stat & self.io.mask;
            if due == 0 {
                return;
            }
            let line = due.trailing_zeros();
            self.io.stat &= !(1 << line);
            if line == dma::LINE {
                while let Some(channel) = self.take_channel() {
                    self.call_handler(line_of(channel));
                }
            } else {
                self.call_handler(line);
            }
        }
    }

    fn call_handler(&mut self, line: u32) {
        let handler = self.system.handlers.get(line as usize).copied().flatten();
        if let Some(handler) = handler {
            self.system.jobs.push_back(Job {
                function: handler.function,
                gp: handler.gp,
                arguments: [handler.argument, 0],
                then: Then::Line(line),
            });
        }
    }

    pub(crate) fn handler_over(&mut self) {
        let result = self.cpu.r[V0];
        let Some((before, then)) = self.system.interrupted.take() else {
            return;
        };
        // The thread that ran may be gone; then another one takes over.
        self.cpu = before;
        match then {
            Then::Nothing => {}
            Then::Line(line) => {
                if result == 0 {
                    self.listen(line, false);
                }
            }
            Then::Alarm(number) => self.alarm_again(number, result),
            Then::Timer(number) => self.timer_again(number, result),
        }
        if self.system.running.is_none() {
            self.system.stale = true;
        }
    }

    /// `after` runs as a handler soon.
    pub(crate) fn soon(&mut self, function: u32, gp: u32, arguments: [u32; 2]) {
        self.system.jobs.push_back(Job {
            function,
            gp,
            arguments,
            then: Then::Nothing,
        });
        self.look = true;
    }

    // ---- fields ----

    pub(crate) fn add_field_handler(&mut self, about: [u32; 4]) -> u32 {
        let [kind, order, function, argument] = about;
        let gp = self.cpu.r[GP];
        let known = &mut self.system.fields;
        if known
            .iter()
            .any(|h| (h.kind, h.function) == (kind, function))
        {
            return error::HANDLER_USED;
        }
        let place = known.partition_point(|h| h.order <= order);
        known.insert(
            place,
            Handler {
                function,
                argument,
                gp,
                kind,
                order,
            },
        );
        0
    }

    pub(crate) fn remove_field_handler(&mut self, kind: u32, function: u32) -> u32 {
        let before = self.system.fields.len();
        self.system
            .fields
            .retain(|h| (h.kind, h.function) != (kind, function));
        if self.system.fields.len() == before {
            error::NO_HANDLER
        } else {
            0
        }
    }

    /// The part of the picture that is seen is over (0), or begins (1).
    pub(crate) fn field_turn(&mut self, kind: u32) {
        let handlers = self.system.fields.clone();
        for handler in handlers.iter().filter(|h| h.kind == kind) {
            self.soon(handler.function, handler.gp, [handler.argument, 0]);
        }
        for thread in self.waiting(|wait| *wait == Wait::Field(kind)) {
            self.go_on(thread, 0);
        }
        self.interrupt(if kind == 0 { 0 } else { 11 });
    }

    // ---- alarms ----

    /// `clock` names a number of cycles, 64 bits.
    pub(crate) fn set_alarm(&mut self, clock: u32, function: u32, argument: u32) -> u32 {
        let after = self.clock_at(clock).max(100);
        let number = self.system.alarms.iter().map(|a| a.number).max();
        let number = number.unwrap_or(0) + 1;
        self.system.alarms.push(Alarm {
            number,
            function,
            argument,
            gp: self.cpu.r[GP],
            at: self.now() + after,
        });
        self.plan(after, Due::Alarm(number));
        0
    }

    pub(crate) fn clock_at(&mut self, at: u32) -> u64 {
        u64::from(self.read32(at)) | u64::from(self.read32(at.wrapping_add(4))) << 32
    }

    pub(crate) fn give_clock(&mut self, at: u32, value: u64) {
        self.give_all(at, &[value as u32, (value >> 32) as u32]);
    }

    pub(crate) fn cancel_alarm(&mut self, function: u32, argument: u32) -> u32 {
        let alarms = &mut self.system.alarms;
        let place = alarms
            .iter()
            .position(|a| (a.function, a.argument) == (function, argument));
        let Some(place) = place else {
            return error::NO_ALARM;
        };
        let number = alarms.remove(place).number;
        self.cancel(Due::Alarm(number));
        0
    }

    pub(crate) fn alarm_due(&mut self, number: u32) {
        let alarm = self.system.alarms.iter().find(|a| a.number == number);
        if let Some(alarm) = alarm.copied() {
            self.system.jobs.push_back(Job {
                function: alarm.function,
                gp: alarm.gp,
                arguments: [alarm.argument, 0],
                then: Then::Alarm(number),
            });
        }
    }

    fn alarm_again(&mut self, number: u32, after: u32) {
        let now = self.now();
        let alarms = &mut self.system.alarms;
        let Some(place) = alarms.iter().position(|a| a.number == number) else {
            return;
        };
        if after == 0 {
            alarms.remove(place);
            return;
        }
        let at = (alarms[place].at + u64::from(after)).max(now + 100);
        alarms[place].at = at;
        self.plan(at - now, Due::Alarm(number));
    }

    // ---- timers ----

    /// Gives a timer's number plus one.
    pub(crate) fn take_timer(&mut self, source: u32, size: u32, prescale: u32) -> u32 {
        // The dots' clock is only at the first, lines at the second and fourth; the third
        // can divide by 8, the last two by up to 256.
        let order: &[usize] = match (source, size) {
            (2, _) => &[0],
            (4, 32) => &[3],
            (4, _) => &[1, 3],
            (_, 32) if prescale <= 1 => &[4, 5, 3],
            (_, 32) => &[4, 5],
            _ if prescale <= 1 => &[2, 0, 1],
            _ if prescale == 8 => &[2],
            _ => &[],
        };
        let free = order.iter().find(|n| !self.system.hard_timers[**n].used);
        match free {
            Some(&number) => {
                self.system.hard_timers[number].used = true;
                number as u32 + 1
            }
            None => error::NO_TIMER,
        }
    }

    pub(crate) fn timer_call(&mut self, function: u32, about: [u32; 4]) -> u32 {
        let [id, a, b, c] = about;
        let number = id.wrapping_sub(1) as usize;
        let Some(timer) = self.system.hard_timers.get_mut(number) else {
            return error::NO_TIMER;
        };
        match function {
            6 => {
                *timer = HardTimer::default();
                self.set_timer(number, 1, 0);
            }
            7 => self.set_timer(number, 1, a),
            8 => return self.timers[number].mode,
            9 => self.set_timer(number, 0, a),
            10 => return self.timer_count(number),
            11 => self.set_timer(number, 2, a),
            12 => return self.timers[number].target,
            16 => return timers::line(number),
            // A function for when the count reaches a number.
            20 => {
                (timer.compare, timer.function, timer.argument) = (a, b, c);
                timer.gp = self.cpu.r[GP];
            }
            21 => {}
            // How it counts: what, how, divided by what.
            22 => {
                let outside = if a == 1 { 0 } else { 0x100 };
                let divided = match (number, c) {
                    (2, 8) => 0x200,
                    (3.., 8) => 0x2000,
                    (3.., 16) => 0x4000,
                    (3.., 256) => 0x6000,
                    _ => 0,
                };
                timer.mode = outside | divided | b & 7;
            }
            23 => {
                let calls = if timer.function != 0 { 0x58 } else { 0 };
                let (mode, compare) = (timer.mode | calls, timer.compare);
                self.io.mask |= 1 << timers::line(number);
                self.set_timer(number, 1, mode);
                self.set_timer(number, 2, compare);
            }
            24 => self.set_timer(number, 1, 0),
            _ => self.note(|| format!("timer function {function}")),
        }
        0
    }

    /// A timer whose function the system knows reached its number.
    pub(crate) fn timer_function(&mut self, number: usize) -> bool {
        let timer = self.system.hard_timers[number];
        if timer.function == 0 {
            return false;
        }
        self.system.jobs.push_back(Job {
            function: timer.function,
            gp: timer.gp,
            arguments: [timer.argument, 0],
            then: Then::Timer(number),
        });
        self.look = true;
        true
    }

    /// The function gives the next number to reach, or zero for no more.
    fn timer_again(&mut self, number: usize, compare: u32) {
        if compare == 0 {
            self.set_timer(number, 1, 0);
        } else if self.system.hard_timers[number].compare != compare {
            self.system.hard_timers[number].compare = compare;
            self.set_timer(number, 2, compare);
        }
    }

    pub(crate) fn time(&self) -> u64 {
        self.now()
    }

    pub(crate) fn microseconds(&mut self, count: u32, to: u32) {
        self.give_clock(to, cycles(count.into()));
    }
}

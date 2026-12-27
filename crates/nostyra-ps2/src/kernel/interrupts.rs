//! Interrupts reach programs as calls of their handlers, one after the other. What runs
//! at the time is set aside until all of them are done.

use super::{Kernel, RETURN};
use crate::console::{Console, Event};
use crate::ee::cpu::status;

/// Who raised an interrupt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Line(u32),
    Channel(u32),
}

kept_choice!(Source {
    0 Line(number),
    1 Channel(number),
});

impl Default for Source {
    fn default() -> Self {
        Self::Line(0)
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Handler {
    id: u32,
    source: Source,
    function: u32,
    argument: u32,
    gp: u32,
    on: bool,
}

kept!(Handler {
    id,
    source,
    function,
    argument,
    gp,
    on
});

/// A call to be made.
#[derive(Clone, Copy, Default, Debug)]
pub struct Call {
    function: u32,
    arguments: [u32; 3],
    gp: u32,
}

kept!(Call {
    function,
    arguments,
    gp
});

#[derive(Clone, Copy, Default, Debug)]
pub struct Alarm {
    id: u32,
    at: u64,
    lines: u32,
    function: u32,
    argument: u32,
    gp: u32,
}

kept!(Alarm {
    id,
    at,
    lines,
    function,
    argument,
    gp
});

const FAILED: u32 = u32::MAX;

impl Kernel {
    pub(super) fn switch_handler(&mut self, id: u32, on: bool) -> u32 {
        match self.handlers.iter_mut().find(|handler| handler.id == id) {
            Some(handler) => {
                handler.on = on;
                id
            }
            None => FAILED,
        }
    }

    pub(super) fn remove_handler(&mut self, source: Source, id: u32) -> u32 {
        self.handlers.retain(|handler| handler.id != id);
        let left = self.handlers.iter().filter(|h| h.source == source).count();
        left as u32
    }
}

impl Console {
    /// `next` is 0 for a handler before all others, or the one that it comes before.
    pub(super) fn add_handler(
        &mut self,
        source: Source,
        function: u32,
        next: u32,
        argument: u32,
    ) -> u32 {
        let gp = self.cpu.r32(28);
        let kernel = &mut self.kernel;
        let id = kernel.next_handler;
        kernel.next_handler += 1;
        let handler = Handler {
            id,
            source,
            function,
            argument,
            gp,
            on: true,
        };
        let place = match next {
            0 => 0,
            next => kernel
                .handlers
                .iter()
                .position(|handler| handler.id == next)
                .unwrap_or(kernel.handlers.len()),
        };
        kernel.handlers.insert(place, handler);
        id
    }

    /// Begins with the handlers of what is raised, if the program lets it.
    pub fn serve(&mut self) {
        if self.kernel.in_handler() {
            return;
        }
        if !self.cpu.interrupts_on() && self.kernel.running.is_some() {
            return;
        }
        let lines = self.loose.stat & self.loose.mask;
        for line in (0..15).filter(|line| lines >> line & 1 != 0) {
            self.loose.stat &= !(1 << line);
            self.queue_handlers(Source::Line(line), line);
        }
        let channels = self.dma.stat & self.dma.stat >> 16 & 0x3FF;
        for channel in (0..10).filter(|channel| channels >> channel & 1 != 0) {
            self.dma.stat &= !(1 << channel);
            self.queue_handlers(Source::Channel(channel), channel);
        }
        self.begin_calls();
    }

    fn begin_calls(&mut self) {
        if self.kernel.in_handler() || self.kernel.calls.is_empty() {
            return;
        }
        self.counts.interrupts += 1;
        let runs = self.kernel.running.is_some();
        self.kernel.interrupted = Some(runs.then(|| Box::new(self.cpu.clone())));
        self.cpu.cop0[12] |= status::EXL;
        if !self.next_call() {
            self.handler_over();
        }
    }

    fn queue_handlers(&mut self, source: Source, number: u32) {
        if let Source::Line(line) = source {
            let function = self.read32(super::LINE_TABLE + line * 4);
            if function != 0 {
                self.kernel.calls.push_back(Call {
                    function,
                    arguments: [number, 0, 0],
                    gp: 0,
                });
            }
        }
        let kernel = &mut self.kernel;
        for handler in &kernel.handlers {
            if handler.source == source && handler.on {
                kernel.calls.push_back(Call {
                    function: handler.function,
                    arguments: [number, handler.argument, 0],
                    gp: handler.gp,
                });
            }
        }
    }

    fn next_call(&mut self) -> bool {
        let Some(call) = self.kernel.calls.pop_front() else {
            return false;
        };
        for (i, argument) in call.arguments.into_iter().enumerate() {
            self.cpu.set32(super::A0 + i, argument);
        }
        self.cpu.set32(28, call.gp);
        self.cpu.set32(29, Self::handler_stack());
        self.cpu.set32(31, RETURN);
        self.cpu.pc = call.function;
        true
    }

    /// A handler returned.
    pub(super) fn handler_over(&mut self) {
        if self.next_call() {
            return;
        }
        if let Some(interrupted) = self.kernel.interrupted.take() {
            if let Some(cpu) = interrupted {
                self.resume(&cpu);
            }
            self.cpu.cop0[12] &= !status::EXL;
        }
        self.reschedule();
        self.look_soon();
    }

    /// `eret`: programs that bring parts of a system themselves call functions of the
    /// program with it. A handler stays one until it returns.
    pub fn return_from_exception(&mut self) {
        if !self.kernel.in_handler() {
            self.cpu.cop0[12] &= !(status::EXL | status::ERL);
        }
        self.cpu.pc = self.cpu.cop0[14];
    }

    pub(super) fn set_alarm(&mut self, lines: u32, function: u32, argument: u32) -> u32 {
        let lines = lines & 0xFFFF;
        let id = (1..).find(|id| self.kernel.alarms.iter().all(|a| a.id != *id));
        let id = id.unwrap_or(1);
        self.kernel.alarms.push(Alarm {
            id,
            at: self.now() + u64::from(lines) * self.timing.line,
            lines,
            function,
            argument,
            gp: self.cpu.r32(28),
        });
        self.plan_alarm();
        id
    }

    pub(super) fn release_alarm(&mut self, id: u32) -> u32 {
        self.kernel.alarms.retain(|alarm| alarm.id != id);
        self.plan_alarm();
        id
    }

    fn plan_alarm(&mut self) {
        let next = self.kernel.alarms.iter().map(|alarm| alarm.at).min();
        self.plan(Event::Alarm as usize, next.unwrap_or(u64::MAX));
    }

    pub fn alarm_due(&mut self) {
        let now = self.now();
        let kernel = &mut self.kernel;
        for alarm in kernel.alarms.iter().filter(|alarm| alarm.at <= now) {
            kernel.calls.push_back(Call {
                function: alarm.function,
                arguments: [alarm.id, alarm.lines, alarm.argument],
                gp: alarm.gp,
            });
        }
        kernel.alarms.retain(|alarm| alarm.at > now);
        self.plan_alarm();
        self.begin_calls();
    }

    /// The vertical blank writes to the places that a program named.
    pub fn vblank_flag(&mut self) {
        let [flag, state] = std::mem::take(&mut self.kernel.vblank_flags);
        if flag != 0 {
            self.write32(flag, 1);
        }
        if state != 0 {
            let value = self.gs.private.csr;
            self.write64(state, value);
        }
    }
}

//! Translated code: blocks of the program's instructions, rewritten for the machine that runs
//! the core. Whatever it does, it does bit for bit as the interpreter does it, at the same
//! time on the console's clock. The interpreter still runs what is rare, and finds the loops
//! that only wait: see `wait.rs`.

#[cfg(translates)]
mod blocks;
#[cfg(translates)]
mod calls;
#[cfg(translates)]
mod known;
#[cfg(all(translates, target_arch = "aarch64"))]
#[path = "arm64/mod.rs"]
mod machine;
#[cfg(all(translates, target_arch = "x86_64"))]
#[path = "x64/mod.rs"]
mod machine;
#[cfg(translates)]
mod memory;
#[cfg(translates)]
mod translate;

#[cfg(test)]
#[cfg(translates)]
mod tests;

#[cfg(translates)]
use crate::bus::Bus;
use crate::console::Console;
#[cfg(translates)]
use crate::run::is_code;
use crate::run::run;

/// How much was translated.
#[derive(Default, Clone, Copy, Debug)]
pub struct Work {
    pub blocks: u64,
    pub instructions: u64,
    /// Units of machine code.
    pub written: u64,
    pub dropped: u64,
    pub cleared: u64,
    /// Time on the console's clock in translated code, and with the interpreter looking for
    /// loops that only wait.
    pub ran: u64,
    pub looked: u64,
    /// How often translated code was entered.
    pub entered: u64,
    /// Instructions that it left to the interpreter.
    pub executed: u64,
}

#[derive(Default)]
pub struct Jit {
    /// Everything is interpreted.
    pub is_off: bool,
    /// Away while it runs.
    #[cfg(translates)]
    blocks: Option<Box<blocks::Blocks>>,
    #[cfg(translates)]
    is_refused: bool,
    #[cfg(translates)]
    times: Times,
}

/// The clock while translated code runs. It counts down what is left of a slice, in
/// `cpu.slice`.
#[cfg(translates)]
#[derive(Default)]
struct Times {
    /// The time at which nothing is left.
    ends: u64,
    executed: u64,
    ran: u64,
    looked: u64,
}

/// Longer than anything between two events.
#[cfg(translates)]
const LONGEST_SLICE: u64 = 1 << 30;

#[cfg(translates)]
impl Times {
    /// The slice from `now` on. The block that begins or goes on has already taken `spent`,
    /// which is not subtracted yet.
    fn begin(&mut self, bus: &Bus, now: u64, spent: u32) -> i32 {
        let ends = bus.next_event.min(bus.watch.look_at);
        self.ends = ends.clamp(now, now + LONGEST_SLICE);
        (self.ends - now) as i32 + spent as i32
    }

    /// Nothing is left from `now` on: the next jump leaves.
    fn stop(&mut self, now: u64, spent: u32) -> i32 {
        self.ends = now;
        spent as i32
    }

    fn now(&self, slice: i32) -> u64 {
        self.ends.wrapping_add_signed(-i64::from(slice))
    }
}

impl Jit {
    #[cfg(translates)]
    pub fn work(&self) -> Work {
        let work = self.blocks.as_ref().map(|blocks| blocks.work());
        Work {
            executed: self.times.executed,
            ran: self.times.ran,
            looked: self.times.looked,
            ..work.unwrap_or_default()
        }
    }

    #[cfg(translates)]
    fn take(&mut self) -> Option<Box<blocks::Blocks>> {
        if self.is_off || self.is_refused {
            return None;
        }
        if self.blocks.is_none() {
            self.blocks = blocks::Blocks::new().map(Box::new);
            self.is_refused = self.blocks.is_none();
        }
        self.blocks.take()
    }
}

impl Console {
    /// Runs the program until the next event, or until it sleeps.
    pub fn run(&mut self) {
        #[cfg(translates)]
        if let Some(mut blocks) = self.jit.take() {
            self.run_blocks(&mut blocks);
            self.jit.blocks = Some(blocks);
            return;
        }
        self.interpret();
    }

    fn interpret(&mut self) {
        let memory = self.memory.parts();
        run(&mut self.cpu, memory, &mut self.bus, &mut self.clock);
    }

    #[cfg(translates)]
    fn run_blocks(&mut self, blocks: &mut blocks::Blocks) {
        loop {
            let pc = self.cpu.pc;
            if pc & 1 != 0 || !is_code(pc) {
                // The interpreter knows what happens then.
                return self.interpret();
            }
            if self.clock >= self.bus.watch.look_at {
                // It looks for a loop that waits, and comes back when it has looked.
                let skipped = self.bus.profile.waiting;
                let start = self.clock;
                self.bus.watch.is_only_look = true;
                self.interpret();
                self.bus.watch.is_only_look = false;
                let skipped = self.bus.profile.waiting - skipped;
                self.jit.times.looked += self.clock - start - skipped;
            } else {
                let spent = 0;
                self.cpu.slice = self.jit.times.begin(&self.bus, self.clock, spent);
                let why = blocks.enter(self);
                let start = std::mem::replace(&mut self.clock, self.jit.times.now(self.cpu.slice));
                self.jit.times.ran += self.clock - start;
                match why {
                    translate::INTERPRET => self.interpret_one_run(),
                    translate::LOOK => {}
                    _ => continue,
                }
            }
            if self.cpu.sleeps || self.clock >= self.bus.next_event {
                return;
            }
        }
    }

    /// Interprets up to the next place where events are looked at.
    #[cfg(translates)]
    fn interpret_one_run(&mut self) {
        // An event that is always due. Whoever wants to look at once writes 0 instead.
        const DUE: u64 = 1;
        let next_event = std::mem::replace(&mut self.bus.next_event, DUE);
        // There is nothing to be found out about loops with that.
        let look_at = std::mem::replace(&mut self.bus.watch.look_at, u64::MAX);
        self.interpret();
        self.bus.watch.look_at = look_at;
        if self.bus.next_event != 0 {
            let first = self.bus.due.iter().copied().min().unwrap_or(next_event);
            self.bus.next_event = next_event.min(first);
        }
    }
}

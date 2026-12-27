//! The other computer's system: threads, what they wait for, memory, interrupts, and the
//! libraries that its built-in modules offer to the others.

mod drive;
mod files;
mod interrupts;
mod library;
mod memory;
mod pools;
mod print;
mod rpc;
mod text;
mod threads;
mod waits;

use super::cpu::{Cpu, A0, CALL, RA, SP, V0};
use super::Side;
pub(crate) use library::number_of;
use std::collections::VecDeque;
pub(crate) use threads::Wait;

/// Errors as programs see them.
pub mod error {
    const fn minus(value: i32) -> u32 {
        -value as u32
    }
    pub const NO_HANDLER: u32 = minus(105);
    pub const HANDLER_USED: u32 = minus(104);
    pub const INTERRUPTS_OFF: u32 = minus(102);
    pub const NO_TIMER: u32 = minus(150);
    pub const NOT_LINKED: u32 = minus(200);
    pub const NOT_A_MODULE: u32 = minus(201);
    pub const NO_MODULE: u32 = minus(202);
    pub const NO_FILE: u32 = minus(203);
    pub const LIBRARY_KNOWN: u32 = minus(212);
    pub const NO_LIBRARY: u32 = minus(213);
    pub const NO_MEMORY: u32 = minus(400);
    pub const BAD_PRIORITY: u32 = minus(403);
    pub const NO_THREAD: u32 = minus(407);
    pub const NO_SEMA: u32 = minus(408);
    pub const NO_EVENT: u32 = minus(409);
    pub const NO_BOX: u32 = minus(410);
    pub const NO_FPL: u32 = minus(412);
    pub const DORMANT: u32 = minus(413);
    pub const NOT_DORMANT: u32 = minus(414);
    pub const NOT_SUSPENDED: u32 = minus(415);
    pub const NOT_WAITING: u32 = minus(416);
    pub const RELEASED: u32 = minus(418);
    pub const SEMA_ZERO: u32 = minus(419);
    pub const SEMA_FULL: u32 = minus(420);
    pub const EVENT_NOT_SET: u32 = minus(421);
    pub const EVENT_USED: u32 = minus(422);
    pub const NO_MESSAGE: u32 = minus(424);
    pub const DELETED: u32 = minus(425);
    pub const BAD_BLOCK: u32 = minus(426);
    pub const NO_ALARM: u32 = minus(105);
}

/// Where functions that the system called come back to.
pub mod back {
    pub const HANDLER: u32 = 0;
    pub const THREAD: u32 = 1;
    pub const MODULE: u32 = 2;
    pub const REQUEST: u32 = 3;
    pub const REQUEST_LOOP: u32 = 4;
    pub const COUNT: u32 = 5;
}

/// The places above are in memory from here on, a word each.
pub const BACK: u32 = 0x400;
const HANDLER_STACK: u32 = 0x1_E000;

pub const fn back_to(place: u32) -> u32 {
    BACK + place * 16
}

/// A function that runs as an interrupt handler.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Job {
    pub function: u32,
    pub gp: u32,
    pub arguments: [u32; 2],
    pub then: Then,
}

kept!(Job {
    function,
    gp,
    arguments,
    then
});

/// What its result means.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Then {
    #[default]
    Nothing,
    /// Zero turns the line off.
    Line(u32),
    /// The next time, or zero.
    Alarm(u32),
    Timer(usize),
}

kept_choice!(Then {
    0 Nothing,
    1 Line(number),
    2 Alarm(number),
    3 Timer(number),
});

#[derive(Default)]
pub struct System {
    pub threads: Vec<Option<threads::Thread>>,
    ready: VecDeque<usize>,
    pub running: Option<usize>,
    semas: Vec<Option<waits::Sema>>,
    events: Vec<Option<waits::Events>>,
    boxes: Vec<Option<waits::Mailbox>>,
    pools: Vec<Option<pools::Pool>>,
    heaps: Vec<pools::Heap>,
    /// Memory that is given away: place and size, in order.
    blocks: Vec<(u32, u32)>,

    handlers: Vec<Option<interrupts::Handler>>,
    fields: Vec<interrupts::Handler>,
    alarms: Vec<interrupts::Alarm>,
    hard_timers: [interrupts::HardTimer; 6],
    jobs: VecDeque<Job>,
    /// What an interrupt handler interrupted, and what its result means.
    interrupted: Option<(Cpu, Then)>,
    /// The program does not want interrupts, or no other threads.
    interrupts_off: bool,
    threads_stay: bool,
    /// Another thread should run as soon as that is possible.
    stale: bool,

    pub libraries: Vec<library::Library>,
    pub modules: Vec<Option<super::loader::Module>>,
    pub next_module: u32,
    servers: Vec<rpc::Server>,
    commands: rpc::Commands,
    drive: drive::Drive,
    /// Numbers of data on its way to the main processor.
    pub sent: u32,
    pub arrived: u32,
}

kept!(System {
    threads,
    ready,
    running,
    semas,
    events,
    boxes,
    pools,
    heaps,
    blocks,
    handlers,
    fields,
    alarms,
    hard_timers,
    jobs,
    interrupted,
    interrupts_off,
    threads_stay,
    stale,
    libraries,
    modules,
    next_module,
    servers,
    commands,
    drive,
    sent,
    arrived
});

/// A new entry in a list where numbers begin with 1.
fn enter<T>(list: &mut Vec<Option<T>>, entry: T) -> u32 {
    let free = (1..list.len()).find(|i| list[*i].is_none());
    let at = free.unwrap_or(list.len().max(1));
    if at >= list.len() {
        list.resize_with(at + 1, || None);
    }
    list[at] = Some(entry);
    at as u32
}

fn entry<T>(list: &mut [Option<T>], number: u32) -> Option<&mut T> {
    list.get_mut(number as usize)?.as_mut()
}

impl System {
    pub fn idle(&self) -> bool {
        self.running.is_none() && self.interrupted.is_none()
    }

    /// Whether every number in it means something: see `state`.
    pub fn is_possible(&self) -> bool {
        let threads = self.threads.len();
        let timer = |then: &Then| !matches!(then, Then::Timer(number) if *number >= 6);
        self.running.is_none_or(|number| number < threads)
            && self.ready.iter().all(|number| *number < threads)
            && self.jobs.iter().all(|job| timer(&job.then))
            && self.interrupted.iter().all(|(_, then)| timer(then))
    }

    pub fn in_handler(&self) -> bool {
        self.interrupted.is_some()
    }
}

impl Side {
    /// Everything as after the console was switched on, or the main program started this
    /// computer again.
    pub fn start_system(&mut self) {
        self.system = System::default();
        self.due.clear();
        self.io = Default::default();
        self.io.on = true;
        self.cpu = Cpu::default();
        self.dma = Default::default();
        self.timers = Default::default();
        self.memory.fill(0);
        for place in 0..back::COUNT {
            self.write32(back_to(place), CALL | place);
        }
    }

    /// An argument of the call that runs; the first four are in registers.
    pub(crate) fn argument(&mut self, i: u32) -> u32 {
        if i < 4 {
            return self.cpu.r[A0 + i as usize];
        }
        let at = self.cpu.r[SP].wrapping_add(i * 4);
        self.read32(at)
    }

    /// A place where a program wants something written, unless it is zero.
    fn give(&mut self, at: u32, value: u32) {
        if at != 0 {
            self.write32(at, value);
        }
    }

    fn give_all(&mut self, at: u32, values: &[u32]) {
        for (i, value) in values.iter().enumerate() {
            self.write32(at.wrapping_add(i as u32 * 4), *value);
        }
    }

    /// The program is at an instruction that calls the system.
    pub fn call(&mut self, number: u32) {
        // Whatever a call does takes a while.
        self.used += 40;
        let (library, function) = (number >> 16, number & 0xFFFF);
        if library == 0 {
            return self.came_back(function);
        }
        self.cpu.pc = self.cpu.r[RA];
        if let Some(value) = self.library_call(library, function) {
            self.cpu.r[V0] = value;
        }
    }

    fn came_back(&mut self, place: u32) {
        match place {
            back::HANDLER => self.handler_over(),
            back::THREAD => self.exit_thread(false),
            back::MODULE => self.module_started(),
            back::REQUEST => self.request_done(),
            _ => self.request_loop(),
        }
    }

    /// Starts what is to run next: a handler, or another thread.
    pub fn system_turn(&mut self) {
        self.take_interrupts();
        if self.system.interrupted.is_none() && !self.system.interrupts_off {
            if let Some(job) = self.system.jobs.pop_front() {
                let before = self.cpu.clone();
                self.system.interrupted = Some((before, job.then));
                self.cpu.pc = job.function;
                self.cpu.r[A0..A0 + 2].copy_from_slice(&job.arguments);
                self.cpu.r[super::cpu::GP] = job.gp;
                self.cpu.r[SP] = HANDLER_STACK - 64;
                self.cpu.r[RA] = back_to(back::HANDLER);
                return;
            }
        }
        if self.system.stale {
            self.switch();
        }
    }
}

//! What the console's own system does for programs: made anew here, by the published
//! descriptions of its calls. A call is one step; its price is that of the instruction.

mod calls;
mod interrupts;
mod sema;
mod settings;
mod threads;

use crate::console::Console;
use crate::ee::cpu::Cpu;
use interrupts::{Alarm, Call, Handler};
use sema::Sema;
use std::collections::VecDeque;
use threads::Thread;

/// Code of this system's own, in the part of memory that belongs to the console's.
const RETURN: u32 = 0x0008_0000;
const THREAD_END: u32 = 0x0008_0010;
/// Where calls return to that a program made its own.
const OWN_CALL_END: u32 = 0x0008_0020;
/// The table of the calls' functions. Programs look for it, read it and change it.
const CALL_TABLE: u32 = 0x0001_0000;
/// The functions for the system's own calls: four instructions for each number.
const CALL_CODE: u32 = 0x0001_1000;
const CALLS: u32 = 256;
/// Behind the calls the table has a function for each line of the interrupt controller:
/// programs that bring an alarm of their own put it at the place of timer 3's.
const LINE_TABLE: u32 = CALL_TABLE + (256 + 32) * 4;
/// A handler that ran as an ordinary program gives back to the system.
const RESUME: u32 = 8;
/// The stack for handlers of interrupts, which grows down from here.
const HANDLER_STACK: u32 = 0x000A_0000;
/// Where programs are loaded from: their own memory begins here.
pub const FIRST_FREE: u32 = 0x0010_0000;

const SYSCALL: u32 = 12;

/// The names of the registers that calls use.
pub(crate) const V0: usize = 2;
const V1: usize = 3;
pub(crate) const A0: usize = 4;

#[derive(Clone, Default)]
pub struct Kernel {
    pub(crate) threads: Vec<Option<Thread>>,
    /// The thread that runs; none if all of them wait.
    pub(crate) running: Option<usize>,
    /// Threads that could run, for each priority.
    ready: Vec<VecDeque<usize>>,
    semas: Vec<Option<Sema>>,
    handlers: Vec<Handler>,
    next_handler: u32,
    /// Calls of handlers that are still to come, and what they interrupted.
    calls: VecDeque<Call>,
    interrupted: Option<Option<Box<Cpu>>>,
    alarms: Vec<Alarm>,
    /// Places that the next vertical blank writes to.
    vblank_flags: [u32; 2],
    heap_end: u32,
    main_stack: [u32; 2],
    pub(crate) arguments: Vec<String>,
    settings: settings::Settings,
    /// Where calls that the program made its own go on, and the return address that they
    /// must not change.
    own_calls: Vec<(u32, u64)>,
}

kept!(Kernel {
    threads,
    running,
    ready,
    semas,
    handlers,
    next_handler,
    calls,
    interrupted,
    alarms,
    vblank_flags,
    heap_end,
    main_stack,
    arguments,
    settings,
    own_calls
});

impl Kernel {
    /// Whether every number in it means something: see `state`.
    pub fn is_possible(&self) -> bool {
        let threads = self.threads.len();
        self.ready.len() == 128
            && self.running.is_none_or(|id| id < threads)
            && self.ready.iter().flatten().all(|id| *id < threads)
            && self
                .semas
                .iter()
                .flatten()
                .all(|sema| sema.is_possible(threads))
            && self
                .threads
                .iter()
                .flatten()
                .all(|thread| thread.priority < 128)
    }

    /// Nothing to do until something happens.
    pub fn idle(&self) -> bool {
        self.running.is_none() && self.interrupted.is_none()
    }

    fn in_handler(&self) -> bool {
        self.interrupted.is_some()
    }
}

impl Console {
    pub(crate) fn argument(&self, number: usize) -> u32 {
        self.cpu.r32(A0 + number)
    }

    /// Starts a program at its entry, as the only thread.
    pub fn start_program(&mut self, entry: u32, gp: u32, arguments: Vec<String>) {
        for (i, word) in [SYSCALL, 0, 0, 0, 0x2403_0023, SYSCALL, 0, 0, SYSCALL, 0]
            .into_iter()
            .enumerate()
        {
            self.write32(RETURN + i as u32 * 4, word);
        }
        for line in 0..16 {
            self.write32(LINE_TABLE + line * 4, 0);
        }
        for number in 0..CALLS {
            let code = CALL_CODE + number * 16;
            self.write32(CALL_TABLE + number * 4, 0x8000_0000 | code);
            for (i, word) in [0x2403_0000 | number, SYSCALL, 0x03E0_0008, 0]
                .into_iter()
                .enumerate()
            {
                self.write32(code + i as u32 * 4, word);
            }
        }
        let old = std::mem::take(&mut self.kernel);
        self.kernel = Kernel {
            ready: vec![VecDeque::new(); 128],
            // Number 0 is the system's own idle thread.
            threads: vec![None],
            semas: vec![None],
            next_handler: 1,
            settings: old.settings,
            arguments,
            ..Kernel::default()
        };
        let (slice, cop0) = (self.cpu.slice, Cpu::default().cop0);
        self.cpu = Cpu {
            pc: entry,
            slice,
            cop0,
            ..Cpu::default()
        };
        self.cpu.set(28, u64::from(gp));
        self.cpu.set(29, u64::from(0x0200_0000 - 0x100u32));
        self.kernel.threads.push(Some(Thread::first(entry)));
        self.kernel.running = Some(1);
        // The system leaves the line of its alarms' timer on.
        self.loose.mask = 1 << 12;
        self.memory_changed(RETURN, 40);
        self.memory_changed(CALL_CODE, CALLS * 16);
    }

    /// The system call instruction. The program counter is behind it.
    pub fn syscall(&mut self) {
        self.counts.syscalls += 1;
        if self.cpu.pc & 0x1FFF_FFFF == RETURN + 4 {
            return self.handler_over();
        }
        let number = self.cpu.r32(V1) as i32;
        if self.cpu.pc & 0x1FFF_FFFF == OWN_CALL_END + 4 {
            if let Some((pc, ra)) = self.kernel.own_calls.pop() {
                self.cpu.pc = pc;
                self.cpu.gpr[31].0[0] = ra;
            }
            return;
        }
        let native = (self.cpu.pc & 0x1FFF_FFFF).wrapping_sub(CALL_CODE) < CALLS * 16;
        let table = number.unsigned_abs() & (CALLS - 1);
        let to = self.read32(CALL_TABLE + table * 4);
        if !native && to & 0x1FFF_FFFF != CALL_CODE + table * 16 {
            let pc = self.cpu.pc;
            self.note(|| format!("call {number:X} is the program's own, at {to:08X}"));
            // It returns like any function, but the program's return address stays.
            if table != RESUME {
                self.kernel.own_calls.push((pc, self.cpu.r(31)));
                self.cpu.set32(31, OWN_CALL_END);
            }
            self.cpu.pc = to;
            return;
        }
        if let Some(result) = self.system_call(number.unsigned_abs(), number < 0) {
            self.cpu.set32(V0, result);
        }
    }
}

impl Console {
    /// Who waits for what, for finding out why nothing goes on.
    pub fn situation(&self) -> String {
        let mut out = format!(
            "time {} pc {:08X} ra {:08X} status {:08X} running {:?} handler {}\nlines {:04X} \
             mask {:04X} channels {:08X} events {:?}\n",
            self.now(),
            self.cpu.pc,
            self.cpu.r32(31),
            self.cpu.cop0[12],
            self.kernel.running,
            self.kernel.in_handler(),
            self.loose.stat,
            self.loose.mask,
            self.dma.stat,
            self.events,
        );
        for timer in &self.timers {
            out += &format!("{timer:?}\n");
        }
        for (id, thread) in self.kernel.threads.iter().enumerate() {
            if let Some(thread) = thread {
                out += &format!(
                    "thread {id}: entry {:08X} priority {} status {} wait {:?} pc {:08X} ra {:08X}\n",
                    thread.entry,
                    thread.priority,
                    thread.status,
                    thread.wait,
                    thread.cpu.pc,
                    thread.cpu.r32(31)
                );
            }
        }
        for handler in &self.kernel.handlers {
            out += &format!("{handler:X?}\n");
        }
        out
    }
}

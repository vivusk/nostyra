//! Threads: the one with the lowest priority number runs.

use super::{back, back_to, enter, entry, error, Side};
use crate::side::cpu::{Cpu, A0, GP, RA, SP, V0};
use crate::side::Due;

mod status {
    pub const RUNS: u32 = 1;
    pub const READY: u32 = 2;
    pub const WAITS: u32 = 4;
    pub const SUSPENDED: u32 = 8;
    pub const DORMANT: u32 = 16;
}

/// What a thread waits for.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Wait {
    #[default]
    Nothing,
    Sleep,
    Delay,
    Sema(u32),
    /// Bits, how, and where to write what was there.
    Event(u32, u32, u32, u32),
    /// Where to write the message's address.
    Mail(u32, u32),
    /// How much memory out of which pool.
    Pool(u32, u32),
    Field(u32),
    /// The start of a module.
    Module(u32),
    Drive,
}

kept_choice!(Wait {
    0 Nothing,
    1 Sleep,
    2 Delay,
    3 Sema(id),
    4 Event(id, bits, mode, to),
    5 Mail(id, to),
    6 Pool(id, size),
    7 Field(which),
    8 Module(number),
    9 Drive,
});

impl Wait {
    /// The kind and the number, as programs see them.
    fn told(self) -> [u32; 2] {
        match self {
            Self::Nothing => [0, 0],
            Self::Sleep => [1, 0],
            Self::Delay => [2, 0],
            Self::Sema(id) => [3, id],
            Self::Event(id, ..) => [4, id],
            Self::Mail(id, _) => [5, id],
            Self::Pool(id, _) => [6, id],
            _ => [4, 0],
        }
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Thread {
    pub cpu: Cpu,
    pub wait: Wait,
    suspended: bool,
    dormant: bool,
    pub priority: u32,
    first_priority: u32,
    wakeups: u32,
    entry: u32,
    stack: u32,
    stack_size: u32,
    gp: u32,
    attributes: u32,
    option: u32,
    /// The request that it works on, where to go on afterwards, and its queue if it does
    /// nothing else.
    pub request: Option<[u32; 3]>,
    /// The module whose start this is.
    pub module: Option<u32>,
}

kept!(Thread {
    cpu,
    wait,
    suspended,
    dormant,
    priority,
    first_priority,
    wakeups,
    entry,
    stack,
    stack_size,
    gp,
    attributes,
    option,
    request,
    module
});

impl Thread {
    fn status(&self) -> u32 {
        if self.dormant {
            return status::DORMANT;
        }
        let waits = if self.wait == Wait::Nothing {
            0
        } else {
            status::WAITS
        };
        let suspended = if self.suspended { status::SUSPENDED } else { 0 };
        match waits | suspended {
            0 => status::READY,
            both => both,
        }
    }

    fn can_run(&self) -> bool {
        !self.dormant && !self.suspended && self.wait == Wait::Nothing
    }
}

impl Side {
    fn thread(&mut self, number: u32) -> Option<&mut Thread> {
        entry(&mut self.system.threads, number)
    }

    pub(crate) fn own(&self) -> u32 {
        self.system.running.unwrap_or(0) as u32
    }

    fn own_or(&self, number: u32) -> u32 {
        if number == 0 {
            self.own()
        } else {
            number
        }
    }

    pub(crate) fn create_thread(&mut self, at: u32) -> u32 {
        let [attributes, option, entry, size, priority] =
            std::array::from_fn(|i| self.read32(at.wrapping_add(i as u32 * 4)));
        if !(1..127).contains(&priority) {
            return error::BAD_PRIORITY;
        }
        self.new_thread([attributes, option, entry, size, priority])
    }

    pub(crate) fn new_thread(&mut self, about: [u32; 5]) -> u32 {
        let [attributes, option, start, size, priority] = about;
        let size = size.min(1 << 21).next_multiple_of(256);
        let stack = self.allocate(1, size, 0);
        if stack == 0 {
            return error::NO_MEMORY;
        }
        // Unused stack is recognized by this.
        let from = stack as usize;
        self.memory[from..from + size as usize].fill(0xFF);
        let thread = Thread {
            cpu: Cpu::default(),
            wait: Wait::Nothing,
            suspended: false,
            dormant: true,
            priority,
            first_priority: priority,
            wakeups: 0,
            entry: start,
            stack,
            stack_size: size,
            gp: self.cpu.r[GP],
            attributes,
            option,
            request: None,
            module: None,
        };
        enter(&mut self.system.threads, thread)
    }

    pub(crate) fn delete_thread(&mut self, number: u32) -> u32 {
        let Some(thread) = self.thread(number) else {
            return error::NO_THREAD;
        };
        if !thread.dormant {
            return error::NOT_DORMANT;
        }
        let stack = thread.stack;
        self.system.threads[number as usize] = None;
        self.free(stack);
        0
    }

    /// `arguments` are put on the stack; without them the thread gets `argument`.
    pub(crate) fn start_thread(&mut self, number: u32, argument: u32, data: Option<&[u8]>) -> u32 {
        let Some(thread) = self.thread(number) else {
            return error::NO_THREAD;
        };
        if !thread.dormant {
            return error::NOT_DORMANT;
        }
        let mut top = thread.stack + thread.stack_size - 40;
        let mut both = [argument, 0];
        if let Some(data) = data {
            top = (top - (data.len() as u32).min(thread.stack_size / 2)) & !7;
            both = [data.len() as u32, top];
        }
        thread.dormant = false;
        thread.priority = thread.first_priority;
        thread.wakeups = 0;
        thread.cpu = Cpu::default();
        thread.cpu.pc = thread.entry;
        thread.cpu.r[GP] = thread.gp;
        thread.cpu.r[SP] = top - 24;
        thread.cpu.r[RA] = back_to(back::THREAD);
        thread.cpu.r[A0..A0 + 2].copy_from_slice(&both);
        if let Some(data) = data {
            self.put(top, data);
        }
        self.make_ready(number as usize, false);
        0
    }

    fn make_ready(&mut self, number: usize, first: bool) {
        if first {
            self.system.ready.push_front(number);
        } else {
            self.system.ready.push_back(number);
        }
        self.system.stale = true;
        self.look = true;
    }

    /// The running thread stops here; another one runs next.
    fn stop_running(&mut self) {
        if let Some(number) = self.system.running.take() {
            let cpu = self.running_state();
            if let Some(Some(thread)) = self.system.threads.get_mut(number) {
                thread.cpu = cpu;
            }
        }
        self.system.stale = true;
    }

    /// Where the running thread is; a handler may have interrupted it.
    fn running_state(&mut self) -> Cpu {
        match &self.system.interrupted {
            Some((cpu, _)) => cpu.clone(),
            None => self.cpu.clone(),
        }
    }

    /// The running thread waits. What it gets in the end is written by whoever ends that.
    pub(crate) fn wait_for(&mut self, wait: Wait) {
        if let Some(number) = self.system.running {
            self.stop_running();
            if let Some(Some(thread)) = self.system.threads.get_mut(number) {
                thread.wait = wait;
            }
        }
    }

    /// A thread's wait is over, with this result.
    pub(crate) fn go_on(&mut self, number: usize, result: u32) {
        let Some(Some(thread)) = self.system.threads.get_mut(number) else {
            return;
        };
        if thread.wait == Wait::Nothing {
            return;
        }
        thread.wait = Wait::Nothing;
        thread.cpu.r[V0] = result;
        if thread.can_run() {
            self.make_ready(number, false);
        }
    }

    /// The threads that wait like this, those that waited longest first or by priority.
    pub(crate) fn waiting(&self, fits: impl Fn(&Wait) -> bool) -> Vec<usize> {
        self.system
            .threads
            .iter()
            .enumerate()
            .filter(|(_, thread)| thread.as_ref().is_some_and(|thread| fits(&thread.wait)))
            .map(|(number, _)| number)
            .collect()
    }

    /// Lets the thread run that should.
    pub(crate) fn switch(&mut self) {
        let system = &self.system;
        if system.in_handler() || system.interrupts_off || system.threads_stay {
            return;
        }
        let priority = |number: usize| {
            let thread = self.system.threads.get(number).and_then(Option::as_ref);
            thread.map_or(u32::MAX, |thread| thread.priority)
        };
        let best = (0..system.ready.len()).min_by_key(|i| (priority(system.ready[*i]), *i));
        self.system.stale = false;
        let Some(best) = best else {
            return;
        };
        if let Some(number) = self.system.running {
            if priority(number) <= priority(self.system.ready[best]) {
                return;
            }
            self.stop_running();
            let next = self.system.ready.remove(best);
            self.make_ready(number, true);
            self.system.running = next;
        } else {
            self.system.running = self.system.ready.remove(best);
        }
        self.system.stale = false;
        if let Some(number) = self.system.running {
            if let Some(Some(thread)) = self.system.threads.get(number) {
                self.cpu = thread.cpu.clone();
            }
        }
    }

    pub(crate) fn exit_thread(&mut self, delete: bool) {
        let number = self.own();
        self.stop_running();
        self.end_thread(number);
        if delete {
            self.delete_thread(number);
        }
    }

    fn end_thread(&mut self, number: u32) {
        if let Some(thread) = self.thread(number) {
            thread.dormant = true;
            thread.suspended = false;
            thread.wait = Wait::Nothing;
        }
        self.system.ready.retain(|other| *other != number as usize);
        self.cancel(Due::Wake(number as usize));
    }

    pub(crate) fn terminate_thread(&mut self, number: u32) -> u32 {
        match self.thread(number) {
            None => error::NO_THREAD,
            Some(thread) if thread.dormant => error::DORMANT,
            Some(_) => {
                if self.system.running == Some(number as usize) {
                    self.stop_running();
                }
                self.end_thread(number);
                0
            }
        }
    }

    pub(crate) fn change_priority(&mut self, number: u32, priority: u32) -> u32 {
        let number = self.own_or(number);
        if !(1..127).contains(&priority) {
            return error::BAD_PRIORITY;
        }
        match self.thread(number) {
            None => error::NO_THREAD,
            Some(thread) if thread.dormant => error::DORMANT,
            Some(thread) => {
                thread.priority = priority;
                self.system.stale = true;
                0
            }
        }
    }

    pub(crate) fn rotate(&mut self, priority: u32) -> u32 {
        let running = self.system.running.unwrap_or(0);
        let own = self.thread(running as u32).map(|thread| thread.priority);
        if priority == 0 || Some(priority) == own {
            let same = own.is_some_and(|own| {
                let ready = self.system.ready.clone();
                ready.iter().any(|&number| {
                    self.thread(number as u32)
                        .is_some_and(|thread| thread.priority == own)
                })
            });
            if same {
                self.stop_running();
                self.make_ready(running, false);
            }
            return 0;
        }
        let ready = self.system.ready.clone();
        let first = ready.iter().position(|&number| {
            self.thread(number as u32)
                .is_some_and(|thread| thread.priority == priority)
        });
        if let Some(number) = first.and_then(|at| self.system.ready.remove(at)) {
            self.system.ready.push_back(number);
        }
        0
    }

    pub(crate) fn release_wait(&mut self, number: u32) -> u32 {
        match self.thread(number) {
            None => error::NO_THREAD,
            Some(thread) if thread.wait == Wait::Nothing => error::NOT_WAITING,
            Some(_) => {
                self.cancel(Due::Wake(number as usize));
                self.go_on(number as usize, error::RELEASED);
                0
            }
        }
    }

    /// Kind of thread, state, places, priorities, what it waits for.
    pub(crate) fn refer_thread(&mut self, number: u32, at: u32) -> u32 {
        let number = self.own_or(number);
        let runs = self.system.running == Some(number as usize);
        let Some(thread) = self.thread(number) else {
            return error::NO_THREAD;
        };
        let state = if runs { status::RUNS } else { thread.status() };
        let [kind, what] = thread.wait.told();
        let words = [
            thread.attributes,
            thread.option,
            state,
            thread.entry,
            thread.stack,
            thread.stack_size,
            thread.gp,
            thread.first_priority,
            thread.priority,
            kind,
            what,
            thread.wakeups,
            0,
        ];
        self.give_all(at, &words);
        0
    }

    pub(crate) fn sleep(&mut self) -> Option<u32> {
        let own = self.own();
        let thread = self.thread(own)?;
        if thread.wakeups > 0 {
            thread.wakeups -= 1;
            return Some(0);
        }
        self.wait_for(Wait::Sleep);
        None
    }

    pub(crate) fn wake(&mut self, number: u32) -> u32 {
        match self.thread(number) {
            None => error::NO_THREAD,
            Some(thread) if thread.dormant => error::DORMANT,
            Some(thread) if thread.wait == Wait::Sleep => {
                self.go_on(number as usize, 0);
                0
            }
            Some(thread) => {
                thread.wakeups = thread.wakeups.saturating_add(1);
                0
            }
        }
    }

    pub(crate) fn cancel_wakeups(&mut self, number: u32) -> u32 {
        let number = self.own_or(number);
        self.thread(number).map_or(error::NO_THREAD, |thread| {
            std::mem::take(&mut thread.wakeups)
        })
    }

    pub(crate) fn suspend(&mut self, number: u32) -> u32 {
        let number = self.own_or(number);
        match self.thread(number) {
            None => error::NO_THREAD,
            Some(thread) if thread.dormant => error::DORMANT,
            Some(thread) => {
                thread.suspended = true;
                if self.system.running == Some(number as usize) {
                    self.stop_running();
                }
                self.system.ready.retain(|other| *other != number as usize);
                0
            }
        }
    }

    pub(crate) fn resume(&mut self, number: u32) -> u32 {
        match self.thread(number) {
            None => error::NO_THREAD,
            Some(thread) if !thread.suspended => error::NOT_SUSPENDED,
            Some(thread) => {
                thread.suspended = false;
                if thread.can_run() {
                    self.make_ready(number as usize, false);
                }
                0
            }
        }
    }

    pub(crate) fn delay(&mut self, microseconds: u32) {
        let number = self.own() as usize;
        self.plan(cycles(microseconds.into()).max(100), Due::Wake(number));
        self.wait_for(Wait::Delay);
    }

    pub fn delay_over(&mut self, number: usize) {
        self.go_on(number, 0);
    }
}

/// Cycles in so many microseconds.
pub fn cycles(microseconds: u64) -> u64 {
    microseconds * 36_864 / 1000
}

//! Threads: who runs, who waits.

use super::{Kernel, HANDLER_STACK, THREAD_END, V0};
use crate::console::Console;
use crate::ee::cpu::Cpu;

/// States as programs see them.
pub mod state {
    pub const RUNS: u32 = 1;
    pub const READY: u32 = 2;
    pub const WAITS: u32 = 4;
    pub const SUSPENDED: u32 = 8;
    pub const DORMANT: u32 = 16;
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Wait {
    #[default]
    Nothing,
    Sleep,
    Sema(usize),
}

kept_choice!(Wait {
    0 Nothing,
    1 Sleep,
    2 Sema(number),
});

#[derive(Clone)]
pub struct Thread {
    pub cpu: Box<Cpu>,
    /// Bits of `state` but for `RUNS`, which is `READY` here.
    pub status: u32,
    pub wait: Wait,
    pub wakeups: u32,
    pub entry: u32,
    pub stack: u32,
    pub stack_size: u32,
    pub gp: u32,
    pub first_priority: u32,
    pub priority: u32,
    pub attr: u32,
    pub option: u32,
}

kept!(Thread {
    cpu,
    status,
    wait,
    wakeups,
    entry,
    stack,
    stack_size,
    gp,
    first_priority,
    priority,
    attr,
    option
});

impl Default for Thread {
    fn default() -> Self {
        Self::first(0)
    }
}

impl Thread {
    pub fn first(entry: u32) -> Self {
        Self {
            cpu: Box::default(),
            status: state::READY,
            wait: Wait::Nothing,
            wakeups: 0,
            entry,
            stack: 0,
            stack_size: 0,
            gp: 0,
            first_priority: 1,
            priority: 1,
            attr: 0,
            option: 0,
        }
    }
}

const FAILED: u32 = u32::MAX;

impl Kernel {
    pub(super) fn thread(&mut self, id: u32) -> Option<&mut Thread> {
        self.threads.get_mut(id as usize)?.as_mut()
    }

    fn enqueue(&mut self, id: usize, first: bool) {
        let Some(Some(thread)) = self.threads.get(id) else {
            return;
        };
        let queue = &mut self.ready[thread.priority as usize & 127];
        if first {
            queue.push_front(id);
        } else {
            queue.push_back(id);
        }
    }

    pub(super) fn dequeue(&mut self, id: usize) {
        for queue in &mut self.ready {
            queue.retain(|other| *other != id);
        }
    }

    /// A thread's wait is over.
    pub(super) fn release(&mut self, id: usize, result: u32) {
        let Some(Some(thread)) = self.threads.get_mut(id) else {
            return;
        };
        if thread.status & state::WAITS == 0 {
            return;
        }
        thread.cpu.set32(V0, result);
        thread.wait = Wait::Nothing;
        thread.status &= !state::WAITS;
        if thread.status & state::SUSPENDED == 0 {
            thread.status = state::READY;
            self.enqueue(id, false);
        }
    }
}

impl Console {
    /// Lets the thread run that should, unless a handler runs.
    pub(super) fn reschedule(&mut self) {
        if self.kernel.in_handler() {
            return;
        }
        let best = self.kernel.ready.iter().position(|queue| !queue.is_empty());
        let current = self.kernel.running.and_then(|id| {
            let thread = self.kernel.threads[id].as_ref()?;
            (thread.status == state::READY).then_some((id, thread.priority as usize))
        });
        if let Some((_, priority)) = current {
            if best.is_none_or(|best| best >= priority) {
                return;
            }
        }
        if let Some(id) = self.kernel.running.take() {
            if let Some(Some(thread)) = self.kernel.threads.get_mut(id) {
                *thread.cpu = self.cpu.clone();
            }
            if current.is_some() {
                self.kernel.enqueue(id, true);
            }
        }
        let next = best.and_then(|best| self.kernel.ready[best].pop_front());
        match next {
            Some(id) => {
                if let Some(Some(thread)) = &self.kernel.threads.get(id) {
                    self.resume(&thread.cpu.clone());
                }
                self.kernel.running = Some(id);
            }
            None => self.look_soon(),
        }
    }

    /// Takes over the registers of a thread; time and the system's registers go on.
    pub(super) fn resume(&mut self, cpu: &Cpu) {
        let (slice, cop0) = (self.cpu.slice, self.cpu.cop0);
        self.cpu.clone_from(cpu);
        self.cpu.slice = slice;
        self.cpu.cop0 = cop0;
    }

    /// The running thread stops to wait. The result comes from who wakes it.
    pub(super) fn block(&mut self, wait: Wait) {
        if let Some(id) = self.kernel.running {
            if let Some(Some(thread)) = self.kernel.threads.get_mut(id) {
                thread.status = state::WAITS;
                thread.wait = wait;
            }
        }
        self.reschedule();
    }

    pub(super) fn create_thread(&mut self, at: u32) -> u32 {
        let word = |console: &mut Self, i: u32| console.read32(at.wrapping_add(i * 4));
        let mut thread = Thread::first(word(self, 1));
        thread.status = state::DORMANT;
        thread.stack = word(self, 2);
        thread.stack_size = word(self, 3);
        thread.gp = word(self, 4);
        thread.first_priority = word(self, 5) & 127;
        thread.priority = thread.first_priority;
        thread.attr = word(self, 7);
        thread.option = word(self, 8);
        let threads = &mut self.kernel.threads;
        let free = (1..threads.len()).find(|id| threads[*id].is_none());
        let id = free.unwrap_or_else(|| {
            threads.push(None);
            threads.len() - 1
        });
        if id > 255 {
            return FAILED;
        }
        threads[id] = Some(thread);
        id as u32
    }

    pub(super) fn start_thread(&mut self, id: u32, argument: u32) -> u32 {
        let Some(thread) = self.kernel.thread(id) else {
            return FAILED;
        };
        if thread.status != state::DORMANT {
            return FAILED;
        }
        let mut cpu = Cpu {
            pc: thread.entry,
            ..Cpu::default()
        };
        cpu.set32(4, argument);
        cpu.set32(28, thread.gp);
        // Room for what functions keep of their arguments.
        cpu.set32(
            29,
            (thread.stack.wrapping_add(thread.stack_size) & !15).wrapping_sub(0x100),
        );
        cpu.set32(31, THREAD_END);
        *thread.cpu = cpu;
        thread.status = state::READY;
        thread.priority = thread.first_priority;
        thread.wakeups = 0;
        self.kernel.enqueue(id as usize, false);
        self.answer(id);
        self.reschedule();
        id
    }

    /// Writes the result of a call before the thread that made it may lose its turn.
    pub(super) fn answer(&mut self, result: u32) {
        self.cpu.set32(V0, result);
    }

    /// Ends a thread; with `delete`, it is gone for good.
    pub(super) fn end_thread(&mut self, id: u32, delete: bool) -> u32 {
        let Some(thread) = self.kernel.thread(id) else {
            return FAILED;
        };
        let wait = thread.wait;
        thread.status = state::DORMANT;
        thread.wait = Wait::Nothing;
        if let Wait::Sema(sema) = wait {
            self.kernel.leave_sema(sema, id as usize);
        }
        self.kernel.dequeue(id as usize);
        if delete {
            self.kernel.threads[id as usize] = None;
        }
        self.answer(id);
        self.reschedule();
        id
    }

    pub(super) fn change_priority(&mut self, id: u32, priority: u32) -> u32 {
        let id = self.own_id(id);
        let Some(thread) = self.kernel.thread(id) else {
            return FAILED;
        };
        let old = std::mem::replace(&mut thread.priority, priority & 127);
        let waits_for_turn = thread.status == state::READY;
        if waits_for_turn && self.kernel.running != Some(id as usize) {
            self.kernel.dequeue(id as usize);
            self.kernel.enqueue(id as usize, false);
        }
        self.answer(old);
        self.reschedule();
        old
    }

    /// 0 stands for the running thread.
    pub(super) fn own_id(&self, id: u32) -> u32 {
        if id == 0 {
            self.kernel.running.unwrap_or(0) as u32
        } else {
            id
        }
    }

    pub(super) fn rotate(&mut self, priority: u32) -> u32 {
        let priority = priority as usize & 127;
        let running = self.kernel.running.filter(|id| {
            let thread = self.kernel.threads[*id].as_ref();
            thread.is_some_and(|thread| thread.priority as usize == priority)
        });
        self.answer(priority as u32);
        match running {
            Some(id) if !self.kernel.in_handler() => {
                let Some(next) = self.kernel.ready[priority].pop_front() else {
                    return priority as u32;
                };
                if let Some(Some(thread)) = self.kernel.threads.get_mut(id) {
                    *thread.cpu = self.cpu.clone();
                }
                self.kernel.enqueue(id, false);
                self.kernel.ready[priority].push_front(next);
                self.kernel.running = None;
                self.reschedule();
            }
            _ => {
                let queue = &mut self.kernel.ready[priority];
                if let Some(first) = queue.pop_front() {
                    queue.push_back(first);
                }
            }
        }
        priority as u32
    }

    pub(super) fn refer_thread(&mut self, id: u32, at: u32) -> u32 {
        let id = self.own_id(id);
        let runs = self.kernel.running == Some(id as usize);
        let Some(thread) = self.kernel.thread(id) else {
            return FAILED;
        };
        let status = if runs && thread.status == state::READY {
            state::RUNS
        } else {
            thread.status
        };
        let (kind, waits_for) = match thread.wait {
            Wait::Nothing => (0, 0),
            Wait::Sleep => (1, 0),
            Wait::Sema(sema) => (2, sema as u32),
        };
        let words = [
            status,
            thread.entry,
            thread.stack,
            thread.stack_size,
            thread.gp,
            thread.first_priority,
            thread.priority,
            thread.attr,
            thread.option,
            kind,
            waits_for,
            thread.wakeups,
        ];
        if at != 0 {
            for (i, word) in words.into_iter().enumerate() {
                self.write32(at + i as u32 * 4, word);
            }
        }
        status
    }

    pub(super) fn sleep(&mut self) -> Option<u32> {
        let id = self.kernel.running? as u32;
        let thread = self.kernel.thread(id)?;
        if thread.wakeups > 0 {
            thread.wakeups -= 1;
            return Some(id);
        }
        self.block(Wait::Sleep);
        None
    }

    pub(super) fn wake(&mut self, id: u32) -> u32 {
        let Some(thread) = self.kernel.thread(id) else {
            return FAILED;
        };
        if thread.wait == Wait::Sleep {
            self.kernel.release(id as usize, id);
            self.answer(id);
            self.reschedule();
        } else {
            thread.wakeups = thread.wakeups.saturating_add(1);
        }
        id
    }

    pub(super) fn cancel_wakeups(&mut self, id: u32) -> u32 {
        let id = self.own_id(id);
        self.kernel
            .thread(id)
            .map_or(FAILED, |thread| std::mem::take(&mut thread.wakeups))
    }

    /// Ends another thread's wait without what it waited for.
    pub(super) fn release_wait(&mut self, id: u32) -> u32 {
        let Some(thread) = self.kernel.thread(id) else {
            return FAILED;
        };
        let wait = thread.wait;
        if thread.status & state::WAITS == 0 {
            return FAILED;
        }
        if let Wait::Sema(sema) = wait {
            self.kernel.leave_sema(sema, id as usize);
        }
        self.kernel.release(id as usize, FAILED);
        self.answer(id);
        self.reschedule();
        id
    }

    pub(super) fn suspend(&mut self, id: u32) -> u32 {
        let id = self.own_id(id);
        let Some(thread) = self.kernel.thread(id) else {
            return FAILED;
        };
        if thread.status & (state::SUSPENDED | state::DORMANT) != 0 {
            return FAILED;
        }
        thread.status = thread.status & state::WAITS | state::SUSPENDED;
        self.kernel.dequeue(id as usize);
        self.answer(id);
        self.reschedule();
        id
    }

    pub(super) fn go_on(&mut self, id: u32) -> u32 {
        let Some(thread) = self.kernel.thread(id) else {
            return FAILED;
        };
        if thread.status & state::SUSPENDED == 0 {
            return FAILED;
        }
        thread.status &= !state::SUSPENDED;
        if thread.status == 0 {
            thread.status = state::READY;
            self.kernel.enqueue(id as usize, false);
            self.answer(id);
            self.reschedule();
        }
        id
    }

    /// Where handlers of interrupts have their stack.
    pub(super) const fn handler_stack() -> u32 {
        HANDLER_STACK - 0x100
    }
}

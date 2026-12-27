//! Threads: who runs, who waits and for what, callbacks, and interrupts.

use super::sync::is_queue;
use super::{errors, events, object, own, status, wait, Interrupt, Object, Thread, Wait};
use super::{INTERRUPT_STACK, RETURNS, THREADS};
use crate::clock::{MICROSECOND, NEVER};
use crate::console::Console;
use crate::cpu::{reg, Cpu};

/// In the place of a callback's number: the program reads packets of a film.
pub const FILM: u32 = 1;

/// Bytes at the top of each stack that belong to the system.
const STACK_TOP: u32 = 256;
/// Alarms wait so long if too many others call the program already.
const FULL_TIME: u64 = 250 * MICROSECOND;

impl Thread {
    pub fn can_run(&self) -> bool {
        self.status == status::READY && !self.is_suspended
    }
}

impl Console {
    /// The number of a thread in the table. 0 means the one that runs.
    pub fn thread(&self, uid: u32) -> Option<usize> {
        if uid == 0 {
            let current = self.kernel.current as usize;
            return (current < THREADS).then_some(current);
        }
        let mut threads = self.kernel.threads().iter();
        threads.position(|thread| thread.status != status::FREE && thread.uid == uid)
    }

    fn ready(&mut self, number: usize) {
        self.kernel.last_order += 1;
        let thread = &mut self.kernel.threads[number];
        thread.status = status::READY;
        thread.order = self.kernel.last_order;
        thread.wait = Wait::default();
    }

    /// Ends the wait of a thread. The function that it has called returns `result`.
    pub fn wake(&mut self, number: usize, result: u32) {
        let wait = self.kernel.threads[number].wait;
        if wait.timeout != 0 && wait.deadline != NEVER {
            let left = wait.deadline.saturating_sub(self.clock) / MICROSECOND;
            self.write_word(wait.timeout, left as u32);
        }
        self.kernel.threads[number].cpu.r[reg::V0] = result;
        self.ready(number);
    }

    /// Lets the thread that runs wait. What the function returns until then does not matter.
    pub fn sleep(&mut self, wait: Wait) -> u32 {
        let current = self.kernel.current as usize;
        if self.kernel.in_interrupt || current >= THREADS {
            return errors::CAN_NOT_WAIT;
        }
        self.kernel.wait_order += 1;
        let order = self.kernel.wait_order;
        let thread = &mut self.kernel.threads[current];
        thread.status = status::WAITING;
        thread.wait = Wait { order, ..wait };
        0
    }

    /// A wait with an address where the program has written how many microseconds it may take.
    pub fn sleep_for(&mut self, kind: u8, uid: u32, wanted: [u32; 4], timeout: u32) -> u32 {
        let mut deadline = NEVER;
        if timeout != 0 {
            deadline = self.clock + u64::from(self.read_word(timeout)) * MICROSECOND;
        }
        self.sleep(Wait {
            kind,
            object: uid,
            wanted,
            deadline,
            late: errors::WAIT_TIMEOUT,
            timeout,
            with_callbacks: self.with_callbacks,
            ..Wait::default()
        })
    }

    pub fn delay(&mut self, ticks: u64, result: u32) -> u32 {
        self.sleep(Wait {
            kind: wait::DELAY,
            deadline: self.clock + ticks.max(1),
            late: result,
            with_callbacks: self.with_callbacks,
            ..Wait::default()
        });
        result
    }

    /// Threads that wait for something, in the order in which they get it.
    pub fn waiting(&self, kind: u8, uid: u32, by_priority: bool) -> Vec<usize> {
        let threads = self.kernel.threads().iter().enumerate();
        let mut waiting: Vec<usize> = threads
            .filter(|(_, thread)| {
                thread.status == status::WAITING
                    && thread.wait.kind == kind
                    && thread.wait.object == uid
            })
            .map(|(number, _)| number)
            .collect();
        waiting.sort_by_key(|&number| {
            let thread = &self.kernel.threads[number];
            let priority = if by_priority { thread.priority } else { 0 };
            (priority, thread.wait.order)
        });
        waiting
    }

    pub fn count_waiting(&self, kind: u8, uid: u32) -> u32 {
        self.waiting(kind, uid, false).len() as u32
    }

    /// Nobody waits any more. How many it were, the program may want to know.
    pub fn cancel_waits(&mut self, kind: u8, uid: u32, to: u32) {
        if to != 0 {
            let count = self.count_waiting(kind, uid);
            self.write_word(to, count);
        }
        self.wake_all(kind, uid, errors::WAIT_CANCELLED);
    }

    pub fn wake_all(&mut self, kind: u8, uid: u32, result: u32) {
        for number in self.waiting(kind, uid, false) {
            self.wake(number, result);
        }
    }

    /// Whether the thread that runs has turned interrupts off. Then nothing that comes with
    /// time happens, and nobody takes its place. Once it waits, others run with interrupts on.
    fn has_no_interrupts(&self) -> bool {
        let kernel = &self.kernel;
        let current = kernel.threads.get(kernel.current as usize);
        !kernel.in_interrupt
            && current
                .is_some_and(|thread| thread.is_uninterrupted && thread.status == status::READY)
    }

    /// The thread that runs stops, and keeps its registers for later.
    pub fn leave_thread(&mut self) {
        let current = self.kernel.current as usize;
        let Some(thread) = self.kernel.threads.get_mut(current) else {
            return;
        };
        // An interrupt has registers of its own.
        thread.cpu = if self.kernel.in_interrupt {
            self.kernel.cpu_before.clone()
        } else {
            self.cpu.clone()
        };
        self.kernel.current = THREADS as u32;
    }

    /// Chooses the thread that runs next. False if none can.
    pub fn switch(&mut self) -> bool {
        if self.kernel.in_interrupt {
            return true;
        }
        if self.has_no_interrupts() {
            return true;
        }
        self.start_callbacks();
        let kernel = &mut self.kernel;
        let current = kernel.current as usize;
        let is_ready = current < THREADS && kernel.threads[current].can_run();
        if is_ready && !kernel.may_switch {
            return true;
        }
        let threads = kernel.threads().iter().enumerate();
        let best = threads
            .filter(|(_, thread)| thread.can_run())
            .min_by_key(|(number, thread)| {
                // Who runs already goes on, unless somebody is more important.
                let order = if *number == current {
                    i64::MIN
                } else {
                    thread.order
                };
                (thread.priority, order)
            })
            .map(|(number, _)| number);
        if best == Some(current) {
            return true;
        }
        if current < THREADS {
            kernel.threads[current].cpu = self.cpu.clone();
            if is_ready {
                // It is the next one of its priority.
                kernel.first_order -= 1;
                kernel.threads[current].order = kernel.first_order;
            }
        }
        match best {
            Some(best) => {
                kernel.current = best as u32;
                self.cpu = kernel.threads[best].cpu.clone();
                true
            }
            None => {
                kernel.current = THREADS as u32;
                false
            }
        }
    }

    /// The earliest deadline of a thread or an alarm.
    pub fn next_deadline(&self) -> u64 {
        if self.has_no_interrupts() {
            return NEVER;
        }
        let threads = self.kernel.threads().iter();
        let waiting = threads
            .filter(|thread| thread.status == status::WAITING)
            .map(|thread| thread.wait.deadline);
        let objects = self.kernel.objects().iter();
        let alarms = objects
            .filter(|object| matches!(object.kind, object::ALARM | object::TIMER))
            .map(|object| object.time);
        let first = waiting.chain(alarms).min().unwrap_or(NEVER);
        first.min(self.kernel.files_tell_at)
    }

    /// Wakes everybody whose time has come.
    pub fn check_deadlines(&mut self) {
        if self.has_no_interrupts() {
            return;
        }
        for number in 0..self.kernel.threads().len() {
            let thread = &self.kernel.threads[number];
            if thread.status == status::WAITING && thread.wait.deadline <= self.clock {
                let Wait {
                    kind, object, late, ..
                } = thread.wait;
                self.wake(number, late);
                // The next one may want less.
                self.serve(kind, object);
            }
        }
        for number in 0..self.kernel.objects().len() {
            let object = self.kernel.objects[number];
            if object.time > self.clock {
                continue;
            }
            if self.kernel.interrupt_count as usize >= self.kernel.interrupts.len() {
                // There is no room for it: a little later.
                self.kernel.objects[number].time = self.clock + FULL_TIME;
                continue;
            }
            self.kernel.objects[number].time = NEVER;
            match object.kind {
                object::ALARM => {
                    let [entry, argument, ..] = object.values;
                    self.interrupt(Interrupt {
                        entry,
                        arguments: [argument, 0, 0],
                        alarm: object.uid,
                    });
                }
                object::TIMER => self.interrupt(super::timers::interrupt(&object)),
                _ => {}
            }
        }
        if self.kernel.files_tell_at <= self.clock {
            self.tell_of_files();
        }
    }

    // Interrupts.

    /// How many functions may still be made to wait for being called.
    pub fn interrupts_left(&self) -> usize {
        let count = self.kernel.interrupt_count as usize;
        self.kernel.interrupts.len().saturating_sub(count)
    }

    /// Has a function of the program called as soon as possible.
    pub fn interrupt(&mut self, interrupt: Interrupt) {
        let count = self.kernel.interrupt_count as usize;
        if let Some(place) = self.kernel.interrupts.get_mut(count) {
            *place = interrupt;
            self.kernel.interrupt_count += 1;
        }
    }

    /// Begins the next interrupt, if one waits and may run.
    pub fn start_interrupt(&mut self) {
        if self.has_no_interrupts() {
            return;
        }
        let kernel = &mut self.kernel;
        if kernel.interrupt_count == 0 || kernel.in_interrupt {
            return;
        }
        kernel.running = kernel.interrupts[0];
        kernel.interrupts.rotate_left(1);
        kernel.interrupt_count -= 1;
        kernel.in_interrupt = true;
        kernel.cpu_before = self.cpu.clone();
        let mut cpu = Cpu::new();
        cpu.pc = kernel.running.entry;
        cpu.r[reg::A0..reg::A0 + 3].copy_from_slice(&kernel.running.arguments);
        cpu.r[reg::GP] = kernel.gp;
        cpu.r[reg::SP] = INTERRUPT_STACK - 64;
        cpu.r[reg::RA] = RETURNS + own::INTERRUPT_ENDS % 16 * 16;
        self.cpu = cpu;
        self.tell_timer();
    }

    /// An alarm that is gone does not call anybody any more.
    pub fn forget_interrupts(&mut self, alarm: u32) {
        if alarm == 0 {
            // Those of the picture and of the graphics engine are nobody's alarm.
            return;
        }
        let kernel = &mut self.kernel;
        let count = kernel.interrupt_count as usize;
        let mut left = 0;
        for i in 0..count.min(kernel.interrupts.len()) {
            if kernel.interrupts[i].alarm != alarm {
                kernel.interrupts[left] = kernel.interrupts[i];
                left += 1;
            }
        }
        kernel.interrupt_count = left as u32;
    }

    pub fn end_interrupt(&mut self) {
        let result = self.cpu.r[reg::V0];
        let alarm = self.kernel.running.alarm;
        self.kernel.in_interrupt = false;
        self.cpu = self.kernel.cpu_before.clone();
        if alarm == 0 {
            return;
        }
        // It says when it wants to be called again.
        if self.kernel.object(object::TIMER, alarm).is_some() {
            self.end_timer(alarm, result);
            return;
        }
        let again = self.clock + u64::from(result) * MICROSECOND;
        if result == 0 {
            self.kernel.remove(object::ALARM, alarm);
        } else if let Some(alarm) = self.kernel.object(object::ALARM, alarm) {
            alarm.time = again;
        }
    }

    // Callbacks.

    /// Tells a callback that something has happened.
    pub fn notify(&mut self, uid: u32, argument: u32) -> u32 {
        match self.kernel.object(object::CALLBACK, uid) {
            Some(callback) => {
                callback.values[3] += 1;
                callback.values[4] = argument;
                0
            }
            None => errors::UNKNOWN_CALLBACK,
        }
    }

    /// Threads that wait and allow it run their callbacks now.
    pub fn start_callbacks(&mut self) {
        for i in 0..self.kernel.objects().len() {
            let callback = self.kernel.objects[i];
            if callback.kind != object::CALLBACK || callback.values[3] == 0 {
                continue;
            }
            let Some(number) = self.thread(callback.values[2]) else {
                continue;
            };
            let thread = &self.kernel.threads[number];
            if thread.status == status::WAITING
                && thread.wait.with_callbacks
                && thread.callback == 0
            {
                self.start_callback(number, i);
            }
        }
    }

    fn start_callback(&mut self, number: usize, callback: usize) {
        let Object { uid, values, .. } = self.kernel.objects[callback];
        self.kernel.objects[callback].values[3] = 0;
        let thread = &mut self.kernel.threads[number];
        thread.callback = uid;
        thread.cpu_before = thread.cpu.clone();
        thread.wait_before = thread.wait;
        let cpu = &mut thread.cpu;
        cpu.pc = values[0];
        cpu.r[reg::A0] = values[3];
        cpu.r[reg::A0 + 1] = values[4];
        cpu.r[reg::A0 + 2] = values[1];
        cpu.r[reg::SP] = cpu.r[reg::SP].wrapping_sub(64) & !15;
        cpu.r[reg::RA] = RETURNS + own::CALLBACK_ENDS % 16 * 16;
        self.ready(number);
    }

    /// Runs a function of the program on the thread that has called the system. Its result goes
    /// to whoever `what` stands for.
    pub fn call_program(&mut self, entry: u32, arguments: [u32; 3], what: u32) {
        let Some(number) = self.thread(0).filter(|_| !self.kernel.in_interrupt) else {
            return;
        };
        let thread = &mut self.kernel.threads[number];
        thread.callback = what;
        thread.cpu_before = self.cpu.clone();
        thread.wait_before = Wait::default();
        thread.cpu = self.cpu.clone();
        thread.cpu.pc = entry;
        thread.cpu.r[reg::A0..reg::A0 + 3].copy_from_slice(&arguments);
        thread.cpu.r[reg::RA] = RETURNS + own::CALLBACK_ENDS % 16 * 16;
        self.kernel.current = THREADS as u32;
    }

    pub fn end_callback(&mut self) {
        let current = self.kernel.current as usize;
        let result = self.cpu.r[reg::V0];
        let Some(thread) = self.kernel.threads.get_mut(current) else {
            return;
        };
        let uid = std::mem::take(&mut thread.callback);
        thread.cpu = thread.cpu_before.clone();
        self.kernel.current = THREADS as u32;
        thread.wait = thread.wait_before;
        if uid == FILM {
            thread.cpu.r[reg::V0] = result;
            super::film::has_read(self, result);
            return;
        }
        if thread.wait.kind != wait::NOTHING {
            thread.status = status::WAITING;
            // What it waits for may be there by now.
            let Wait { kind, object, .. } = self.kernel.threads[current].wait;
            if matches!(kind, wait::PIPE_FULL | wait::PIPE_EMPTY) {
                self.move_through_pipe(object);
            } else {
                self.serve(kind, object);
            }
        }
        if result != 0 {
            self.kernel.remove(object::CALLBACK, uid);
        }
    }

    /// What the function returns that a thread waits in, if it does not have to wait any
    /// longer. The thread gets what it wants at once.
    fn satisfy(&mut self, number: usize) -> Option<u32> {
        let Wait {
            kind,
            object,
            wanted,
            ..
        } = self.kernel.threads[number].wait;
        match kind {
            wait::SLEEP => {
                let thread = &mut self.kernel.threads[number];
                thread.wakeups = thread.wakeups.checked_sub(1)?;
                Some(0)
            }
            wait::THREAD_END => match self.thread(object) {
                None => Some(errors::UNKNOWN_THREAD),
                Some(other) => {
                    let other = &self.kernel.threads[other];
                    (other.status == status::DORMANT).then_some(other.exit_status)
                }
            },
            wait::LIST => (self.list_state(object).unwrap_or(0) == 0).then_some(0),
            wait::DRAWING => self.first_list().is_none().then_some(0),
            wait::VOLATILE => self.take_volatile(wanted[0], wanted[1]).then_some(0),
            _ => self.take(number, kind, object, wanted),
        }
    }

    /// To be called whenever something has changed that threads may wait for, and when one of
    /// them does not wait any more. Those that get what they want go on.
    pub fn serve(&mut self, kind: u8, object: u32) {
        for number in self.waiting(kind, object, self.serves_by_priority(kind, object)) {
            if let Some(result) = self.satisfy(number) {
                self.wake(number, result);
            } else if is_queue(kind) {
                // Nobody gets past the first one.
                return;
            }
        }
    }

    // Making and ending threads.

    pub fn create_thread(
        &mut self,
        name: [u8; 32],
        entry: u32,
        priority: u32,
        stack_size: u32,
        attributes: u32,
    ) -> u32 {
        let Some(size) = stack_size.max(512).checked_next_multiple_of(256) else {
            return errors::NO_MEMORY;
        };
        let mut free = self.kernel.threads.iter();
        let Some(number) = free.position(|thread| thread.uid == 0) else {
            return errors::NO_MEMORY;
        };
        let Some(stack) = self.allocate(size, true, 256) else {
            return errors::NO_MEMORY;
        };
        self.fill(stack, size, 0xFF);
        self.spend(size);
        self.kernel.has_thread(number);
        let uid = self.kernel.new_uid();
        let thread = &mut self.kernel.threads[number];
        thread.uid = uid;
        thread.name = name;
        thread.status = status::DORMANT;
        thread.entry = entry;
        thread.first_priority = priority;
        thread.priority = priority;
        thread.attributes = attributes;
        thread.stack = stack;
        thread.stack_size = size;
        thread.exit_status = errors::DORMANT;
        thread.wakeups = 0;
        thread.callback = 0;
        thread.wait = Wait::default();
        self.tell_event(events::CREATED, uid);
        uid
    }

    pub fn start_thread(&mut self, uid: u32, size: u32, arguments: u32) -> u32 {
        let Some(number) = self.thread(uid).filter(|_| uid != 0) else {
            return errors::UNKNOWN_THREAD;
        };
        if self.kernel.threads[number].status != status::DORMANT {
            return errors::NOT_DORMANT;
        }
        let gp = self.kernel.gp;
        // Arguments that do not fit into the stack are a mistake, and only begin there.
        let stack_size = self.kernel.threads[number].stack_size;
        let count = size.min(stack_size.saturating_sub(STACK_TOP + 64));
        let bytes = self.read_bytes(arguments, count as usize);
        let thread = &mut self.kernel.threads[number];
        let top = thread
            .stack
            .wrapping_add(stack_size)
            .wrapping_sub(STACK_TOP);
        let mut cpu = Cpu::new();
        cpu.pc = thread.entry;
        let place = top.wrapping_sub(count.next_multiple_of(16));
        cpu.r[reg::A0] = size;
        cpu.r[reg::A0 + 1] = if size > 0 { place } else { 0 };
        cpu.r[reg::GP] = gp;
        cpu.r[reg::K0] = top;
        cpu.r[reg::SP] = place.wrapping_sub(64);
        cpu.r[reg::FP] = place.wrapping_sub(64);
        cpu.r[reg::RA] = RETURNS + own::THREAD_ENDS % 16 * 16;
        thread.cpu = cpu;
        thread.priority = thread.first_priority;
        thread.is_uninterrupted = false;
        thread.is_suspended = false;
        thread.wakeups = 0;
        thread.callback = 0;
        let stack = thread.stack;
        self.write_bytes(place, &bytes);
        self.fill(top, STACK_TOP, 0);
        self.write_word(top.wrapping_add(0xC0), uid);
        self.write_word(top.wrapping_add(0xC8), stack);
        self.ready(number);
        self.tell_event(events::STARTED, uid);
        0
    }

    /// Ends a thread. It stays there until somebody deletes it.
    pub fn end_thread(&mut self, number: usize, result: u32) {
        let thread = &mut self.kernel.threads[number];
        thread.status = status::DORMANT;
        thread.is_suspended = false;
        thread.exit_status = result;
        let Wait { kind, object, .. } = std::mem::take(&mut thread.wait);
        let uid = thread.uid;
        self.serve(wait::THREAD_END, uid);
        self.release_locks(uid);
        self.free_locals(0, uid);
        self.tell_event(events::ENDED, uid);
        // It may have stood in front of others.
        self.serve(kind, object);
    }

    pub fn delete_thread(&mut self, number: usize) {
        let thread = &mut self.kernel.threads[number];
        thread.status = status::FREE;
        let uid = std::mem::take(&mut thread.uid);
        let stack = thread.stack;
        self.free(stack);
        self.tell_event(events::DELETED, uid);
        if self.kernel.current as usize == number {
            self.kernel.current = THREADS as u32;
        }
    }
}

fn number(c: &Console, uid: u32) -> Result<usize, u32> {
    c.thread(uid).ok_or(errors::UNKNOWN_THREAD)
}

/// Lets functions use `?` for errors.
pub fn result(value: Result<u32, u32>) -> u32 {
    match value {
        Ok(value) | Err(value) => value,
    }
}

pub fn create(c: &mut Console) -> u32 {
    let name = c.name(c.a(0));
    c.create_thread(name, c.a(1), c.a(2), c.a(3), c.a(4))
}

pub fn start(c: &mut Console) -> u32 {
    if c.a(0) == 0 {
        return errors::ILLEGAL_THREAD;
    }
    c.start_thread(c.a(0), c.a(1), c.a(2))
}

pub fn exit(c: &mut Console) -> u32 {
    let result = c.a(0);
    if let Some(number) = c.thread(0) {
        c.end_thread(number, result);
    }
    0
}

pub fn exit_and_delete(c: &mut Console) -> u32 {
    let result = c.a(0);
    if let Some(number) = c.thread(0) {
        c.end_thread(number, result);
        c.delete_thread(number);
    }
    0
}

pub fn delete(c: &mut Console) -> u32 {
    result(number(c, c.a(0)).and_then(|number| {
        if c.kernel.threads[number].status != status::DORMANT {
            return Err(errors::NOT_DORMANT);
        }
        c.delete_thread(number);
        Ok(0)
    }))
}

/// Another thread than the one that runs.
fn another(c: &Console, uid: u32) -> Result<usize, u32> {
    let number = number(c, uid)?;
    if uid == 0 || number == c.kernel.current as usize {
        return Err(errors::ILLEGAL_THREAD);
    }
    Ok(number)
}

pub fn terminate(c: &mut Console) -> u32 {
    result(another(c, c.a(0)).and_then(|number| {
        // A thread ends only once.
        if c.kernel.threads[number].status == status::DORMANT {
            return Err(errors::DORMANT);
        }
        c.end_thread(number, errors::TERMINATED);
        Ok(0)
    }))
}

pub fn terminate_and_delete(c: &mut Console) -> u32 {
    result(another(c, c.a(0)).map(|number| {
        if c.kernel.threads[number].status != status::DORMANT {
            c.end_thread(number, errors::TERMINATED);
        }
        c.delete_thread(number);
        0
    }))
}

pub fn id(c: &mut Console) -> u32 {
    c.thread(0)
        .map_or(errors::UNKNOWN_THREAD, |i| c.kernel.threads[i].uid)
}

pub fn current_priority(c: &mut Console) -> u32 {
    c.thread(0).map_or(0, |i| c.kernel.threads[i].priority)
}

pub fn exit_status(c: &mut Console) -> u32 {
    result(number(c, c.a(0)).map(|i| {
        let thread = &c.kernel.threads[i];
        if thread.status == status::DORMANT {
            thread.exit_status
        } else {
            errors::NOT_DORMANT
        }
    }))
}

pub fn change_priority(c: &mut Console) -> u32 {
    let priority = c.a(1);
    result(number(c, c.a(0)).map(|i| {
        c.kernel.last_order += 1;
        let order = c.kernel.last_order;
        let thread = &mut c.kernel.threads[i];
        thread.priority = if priority == 0 {
            thread.priority
        } else {
            priority
        };
        thread.order = order;
        if thread.status == status::WAITING {
            let Wait { kind, object, .. } = thread.wait;
            c.serve(kind, object);
        }
        0
    }))
}

pub fn change_attributes(c: &mut Console) -> u32 {
    let (clear, set) = (c.a(0), c.a(1));
    if let Some(number) = c.thread(0) {
        let thread = &mut c.kernel.threads[number];
        thread.attributes = thread.attributes & !clear | set;
    }
    0
}

pub fn rotate(c: &mut Console) -> u32 {
    // The one that runs goes to the end of its queue.
    let priority = match c.a(0) {
        0 => current_priority(c),
        priority => priority,
    };
    let current = c.kernel.current as usize;
    let threads = c.kernel.threads().iter().enumerate();
    let first = threads
        .filter(|(_, thread)| thread.can_run() && thread.priority == priority)
        .min_by_key(|(i, thread)| (*i != current, thread.order))
        .map(|(i, _)| i);
    if let Some(first) = first {
        if first == current {
            if !c.kernel.in_interrupt {
                c.cpu.r[reg::V0] = 0;
            }
            c.leave_thread();
        }
        c.ready(first);
    }
    0
}

pub fn suspend_dispatch(c: &mut Console) -> u32 {
    std::mem::replace(&mut c.kernel.may_switch, false).into()
}

pub fn resume_dispatch(c: &mut Console) -> u32 {
    c.kernel.may_switch = c.a(0) != 0;
    0
}

pub fn sleep(c: &mut Console) -> u32 {
    let Some(number) = c.thread(0) else {
        return errors::CAN_NOT_WAIT;
    };
    let thread = &mut c.kernel.threads[number];
    if thread.wakeups > 0 {
        thread.wakeups -= 1;
        return 0;
    }
    let with_callbacks = c.with_callbacks;
    c.sleep(Wait {
        kind: wait::SLEEP,
        with_callbacks,
        ..Wait::default()
    })
}

pub fn wakeup(c: &mut Console) -> u32 {
    result(number(c, c.a(0)).map(|i| {
        let thread = &mut c.kernel.threads[i];
        if thread.status == status::WAITING && thread.wait.kind == wait::SLEEP {
            c.wake(i, 0);
        } else {
            thread.wakeups += 1;
        }
        0
    }))
}

pub fn cancel_wakeup(c: &mut Console) -> u32 {
    result(number(c, c.a(0)).map(|i| std::mem::take(&mut c.kernel.threads[i].wakeups)))
}

pub fn release_wait(c: &mut Console) -> u32 {
    result(number(c, c.a(0)).map(|i| {
        let thread = &c.kernel.threads[i];
        if thread.status == status::WAITING {
            let Wait { kind, object, .. } = thread.wait;
            c.wake(i, 0x8002_01AA);
            c.serve(kind, object);
        }
        0
    }))
}

pub fn wait_end(c: &mut Console) -> u32 {
    let (uid, timeout) = (c.a(0), c.a(1));
    result(number(c, uid).map(|i| {
        let thread = &c.kernel.threads[i];
        if thread.status == status::DORMANT {
            thread.exit_status
        } else {
            c.sleep_for(wait::THREAD_END, uid, [0; 4], timeout)
        }
    }))
}

pub fn delay(c: &mut Console) -> u32 {
    // A thread is away for some time even if it asks for less.
    let time = u64::from(c.a(0)).max(200);
    c.delay(time * MICROSECOND, 0)
}

pub fn delay_long(c: &mut Console) -> u32 {
    let time = c.read_long(c.a(0)).clamp(200, 1 << 40);
    c.delay(time * MICROSECOND, 0)
}

pub fn free_stack(c: &mut Console) -> u32 {
    result(number(c, c.a(0)).map(|i| c.kernel.threads[i].stack_size / 2))
}

/// A thread stops where it is, in addition to what it may wait for.
pub fn suspend(c: &mut Console) -> u32 {
    let uid = c.a(0);
    result(number(c, uid).and_then(|i| {
        let is_current = uid == 0 || i == c.kernel.current as usize;
        let thread = &mut c.kernel.threads[i];
        if is_current {
            return Err(errors::ILLEGAL_THREAD);
        }
        if thread.status == status::DORMANT {
            return Err(errors::DORMANT);
        }
        if std::mem::replace(&mut thread.is_suspended, true) {
            return Err(errors::SUSPENDED);
        }
        Ok(0)
    }))
}

pub fn resume(c: &mut Console) -> u32 {
    result(number(c, c.a(0)).and_then(|i| {
        c.kernel.last_order += 1;
        let order = c.kernel.last_order;
        let thread = &mut c.kernel.threads[i];
        if !std::mem::take(&mut thread.is_suspended) {
            return Err(errors::NOT_SUSPENDED);
        }
        thread.order = order;
        Ok(0)
    }))
}

// Callbacks.

pub fn create_callback(c: &mut Console) -> u32 {
    let name = c.name(c.a(0));
    let thread = id(c);
    let values = [c.a(1), c.a(2), thread, 0, 0, 0];
    let uid = c.kernel.add(object::CALLBACK, name, values);
    uid.unwrap_or(errors::NO_MEMORY)
}

pub fn delete_callback(c: &mut Console) -> u32 {
    let uid = c.a(0);
    c.kernel
        .remove(object::CALLBACK, uid)
        .map_or(errors::UNKNOWN_CALLBACK, |_| 0)
}

pub fn notify_callback(c: &mut Console) -> u32 {
    c.notify(c.a(0), c.a(1))
}

pub fn cancel_callback(c: &mut Console) -> u32 {
    let uid = c.a(0);
    let callback = c.kernel.object(object::CALLBACK, uid);
    callback.map_or(errors::UNKNOWN_CALLBACK, |callback| {
        callback.values[3] = 0;
        0
    })
}

pub fn count_callback(c: &mut Console) -> u32 {
    let uid = c.a(0);
    let callback = c.kernel.object(object::CALLBACK, uid);
    callback.map_or(errors::UNKNOWN_CALLBACK, |callback| callback.values[3])
}

pub fn check_callback(c: &mut Console) -> u32 {
    let (Some(number), thread, false) = (c.thread(0), id(c), c.kernel.in_interrupt) else {
        return 0;
    };
    let callback = c.kernel.objects().iter().position(|object| {
        object.kind == object::CALLBACK && object.values[2] == thread && object.values[3] > 0
    });
    let (Some(callback), 0) = (callback, c.kernel.threads[number].callback) else {
        return 0;
    };
    c.cpu.r[reg::V0] = 1;
    c.leave_thread();
    c.start_callback(number, callback);
    0
}

// Alarms and timers.

fn add_alarm(c: &mut Console, time: u64, entry: u32, argument: u32) -> u32 {
    let time = c.clock + time.max(1) * MICROSECOND;
    let values = [entry, argument, 0, 0, 0, 0];
    let Some(uid) = c.kernel.add(object::ALARM, [0; 32], values) else {
        return errors::NO_MEMORY;
    };
    if let Some(alarm) = c.kernel.object(object::ALARM, uid) {
        alarm.time = time;
    }
    uid
}

pub fn set_alarm(c: &mut Console) -> u32 {
    add_alarm(c, c.a(0).into(), c.a(1), c.a(2))
}

pub fn set_long_alarm(c: &mut Console) -> u32 {
    let time = c.read_long(c.a(0)).min(1 << 40);
    add_alarm(c, time, c.a(1), c.a(2))
}

pub fn cancel_alarm(c: &mut Console) -> u32 {
    let uid = c.a(0);
    c.forget_interrupts(uid);
    c.kernel
        .remove(object::ALARM, uid)
        .map_or(errors::UNKNOWN_ALARM, |_| 0)
}

// Interrupts.

pub fn suspend_interrupts(c: &mut Console) -> u32 {
    // In an interrupt, they are off anyway.
    let Some(number) = c.thread(0).filter(|_| !c.kernel.in_interrupt) else {
        return 0;
    };
    let thread = &mut c.kernel.threads[number];
    u32::from(!std::mem::replace(&mut thread.is_uninterrupted, true))
}

pub fn resume_interrupts(c: &mut Console) -> u32 {
    let is_uninterrupted = c.a(0) == 0;
    if let Some(number) = c.thread(0).filter(|_| !c.kernel.in_interrupt) {
        c.kernel.threads[number].is_uninterrupted = is_uninterrupted;
    }
    0
}

/// The interrupt for the gap between two pictures.
const GAP: u32 = 30;

pub fn register_handler(c: &mut Console) -> u32 {
    let [which, number, entry, argument] = [0, 1, 2, 3].map(|i| c.a(i));
    if let (GAP, Some(handler)) = (which, c.kernel.gap_handlers.get_mut(number as usize)) {
        *handler = [entry, argument, 0];
    }
    0
}

pub fn release_handler(c: &mut Console) -> u32 {
    let (which, number) = (c.a(0), c.a(1));
    if let (GAP, Some(handler)) = (which, c.kernel.gap_handlers.get_mut(number as usize)) {
        *handler = [0; 3];
    }
    0
}

fn turn_handler(c: &mut Console, is_on: bool) -> u32 {
    let (which, number) = (c.a(0), c.a(1));
    if let (GAP, Some(handler)) = (which, c.kernel.gap_handlers.get_mut(number as usize)) {
        handler[2] = is_on.into();
    }
    0
}

pub fn enable_handler(c: &mut Console) -> u32 {
    turn_handler(c, true)
}

pub fn disable_handler(c: &mut Console) -> u32 {
    turn_handler(c, false)
}

// Time.

pub fn time_low(c: &mut Console) -> u32 {
    (c.clock / MICROSECOND) as u32
}

pub fn time_wide(c: &mut Console) -> u32 {
    let time = c.clock / MICROSECOND;
    c.cpu.r[reg::V1] = (time >> 32) as u32;
    time as u32
}

pub fn time_at(c: &mut Console) -> u32 {
    let (to, time) = (c.a(0), c.clock / MICROSECOND);
    c.write_long(to, time);
    0
}

pub fn to_clock(c: &mut Console) -> u32 {
    let (time, to) = (c.a(0), c.a(1));
    c.write_long(to, time.into());
    0
}

pub fn to_wide_clock(c: &mut Console) -> u32 {
    c.cpu.r[reg::V1] = 0;
    c.a(0)
}

pub fn from_wide_clock(c: &mut Console) -> u32 {
    let time = u64::from(c.a(0)) | u64::from(c.a(1)) << 32;
    write_seconds(c, time, c.a(2), c.a(3))
}

pub fn from_clock(c: &mut Console) -> u32 {
    let time = c.read_long(c.a(0));
    write_seconds(c, time, c.a(1), c.a(2))
}

fn write_seconds(c: &mut Console, time: u64, seconds: u32, rest: u32) -> u32 {
    if seconds != 0 {
        c.write_word(seconds, (time / 1_000_000) as u32);
        c.write_word(rest, (time % 1_000_000) as u32);
    } else if rest != 0 {
        c.write_word(rest, time as u32);
    }
    0
}

#[cfg(test)]
#[path = "thread_tests.rs"]
#[allow(clippy::expect_used)]
mod tests;

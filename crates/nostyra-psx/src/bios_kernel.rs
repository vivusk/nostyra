//! Exceptions, events, threads and timers of the built-in BIOS.

use crate::bios::{place, reg, stub, stub_address};
use crate::console::Console;
use crate::cpu::{cop0, exception};

/// Offsets in a thread control block.
mod thread {
    pub const SIZE: u32 = 0xC0;
    pub const REGISTERS: u32 = 0x08;
    pub const PC: u32 = 0x88;
    pub const HI: u32 = 0x8C;
    pub const LO: u32 = 0x90;
    pub const STATUS: u32 = 0x94;
    pub const CAUSE: u32 = 0x98;
    pub const FREE: u32 = 0x1000;
    pub const USED: u32 = 0x4000;
    pub const HANDLE: u32 = 0xFF00_0000;
}

/// Offsets in an event control block, and its values.
mod event {
    pub const SIZE: u32 = 0x1C;
    pub const CLASS: u32 = 0;
    pub const STATUS: u32 = 4;
    pub const SPEC: u32 = 8;
    pub const MODE: u32 = 12;
    pub const FUNCTION: u32 = 16;
    pub const HANDLE: u32 = 0xF100_0000;

    pub const FREE: u32 = 0;
    pub const DISABLED: u32 = 0x1000;
    pub const BUSY: u32 = 0x2000;
    pub const READY: u32 = 0x4000;
    pub const CALLS: u32 = 0x1000;
}

/// Event classes by interrupt line, for the last handler of all.
const LINE_CLASSES: [u32; 11] = [1, 2, 3, 4, 5, 6, 6, 8, 11, 9, 10];

/// Larger tables do not fit into the kernel's memory. A damaged one may say anything.
const MOST_EVENTS: u32 = 0x100;
const MOST_THREADS: u32 = 0x20;

const INTERRUPT_STATUS: u32 = 0x1F80_1070;
const INTERRUPT_MASK: u32 = 0x1F80_1074;

impl Console {
    /// Makes new control blocks. All events, threads and handlers are lost.
    pub(crate) fn configure(&mut self, events: u32, threads: u32, stack: u32) {
        let (events, threads) = (events.min(MOST_EVENTS), threads.clamp(1, MOST_THREADS));
        for (i, value) in [events, threads, stack].into_iter().enumerate() {
            self.poke32(place::CONFIGURATION + 4 * i as u32, value);
        }
        self.start_heap(
            place::KERNEL_HEAP,
            place::KERNEL_MEMORY | 0xA000_0000,
            place::KERNEL_MEMORY_SIZE,
        );
        for (table, size) in [
            (place::CHAINS, 4 * 8),
            (place::PROCESS, 4),
            (place::THREADS, threads * thread::SIZE),
            (place::EVENTS, events * event::SIZE),
        ] {
            let block = self.allocate(place::KERNEL_HEAP, size);
            let size = if block == 0 { 0 } else { size };
            self.fill(block, 0, size);
            self.poke32(table, block);
            self.poke32(table + 4, size);
        }
        for i in 0..threads {
            let threads = self.peek32(place::THREADS);
            self.poke_in(threads, i * thread::SIZE, thread::FREE);
        }
        let first = self.peek32(place::THREADS);
        self.poke32(first, thread::USED);
        self.poke32(self.peek32(place::PROCESS), first);
        self.install_handlers();
    }

    fn install_handlers(&mut self) {
        self.install_syscall_handler(0);
        self.install_timer_handlers(1);
        self.install_default_handler(3);
    }

    pub(crate) fn install_syscall_handler(&mut self, priority: u32) {
        self.install_handler(0, priority, stub::SYSCALL, None);
    }

    /// For the three timers, and for the picture as a fourth one.
    pub(crate) fn install_timer_handlers(&mut self, priority: u32) {
        for i in 0..4 {
            let handler = Some(stub::TIMER_HANDLER + i);
            self.install_handler(1 + i, priority, stub::TIMER_CHECK + i, handler);
        }
    }

    pub(crate) fn install_default_handler(&mut self, priority: u32) {
        self.install_handler(5, priority, stub::DEFAULT_HANDLER, None);
    }

    fn install_handler(&mut self, n: u32, priority: u32, check: u32, handler: Option<u32>) {
        let element = place::ELEMENTS + 0x10 * n;
        self.poke32(element + 4, handler.map_or(0, stub_address));
        self.poke32(element + 8, stub_address(check));
        self.poke32(element + 12, 0);
        self.enqueue_handler(priority, element);
    }

    /// The number of a free event or thread, or -1.
    pub(crate) fn find_free_slot(&mut self, table: u32) {
        let (size, state, free, most) = if table == place::EVENTS {
            (event::SIZE, event::STATUS, event::FREE, MOST_EVENTS)
        } else {
            (thread::SIZE, 0, thread::FREE, MOST_THREADS)
        };
        let (first, length) = (self.peek32(table), self.peek32(table + 4));
        let slot =
            (0..most.min(length / size)).find(|n| self.peek_in(first, n * size + state) == free);
        self.give(slot.unwrap_or(u32::MAX));
    }

    /// The start of the list of handlers with a priority from 0 to 3.
    fn chain(&self, priority: u32) -> u32 {
        self.peek32(place::CHAINS).wrapping_add(8 * priority)
    }

    pub(crate) fn enqueue_handler(&mut self, priority: u32, element: u32) {
        let chain = self.chain(priority & 3);
        let next = self.peek32(chain);
        self.poke32(element, next);
        self.poke32(chain, element);
        self.give(0);
    }

    pub(crate) fn dequeue_handler(&mut self, priority: u32, element: u32) {
        let mut link = self.chain(priority & 3);
        // The original finds only the first one. Finding it anyway hurts nobody.
        for _ in 0..64 {
            let next = self.peek32(link);
            if next == element {
                let behind = self.peek32(element);
                self.poke32(link, behind);
                break;
            }
            if next == 0 {
                break;
            }
            link = next;
        }
        self.give(element);
    }

    fn current_thread(&self) -> u32 {
        self.peek32(self.peek32(place::PROCESS))
    }

    /// Saves the registers of the running thread, which goes on at `pc`.
    fn save_thread(&mut self, block: u32, pc: u32) {
        for i in 1..32 {
            self.poke_in(block, thread::REGISTERS + 4 * i, self.cpu.r[i as usize]);
        }
        self.poke_in(block, thread::PC, pc);
        self.poke_in(block, thread::HI, self.cpu.hi);
        self.poke_in(block, thread::LO, self.cpu.lo);
        self.poke_in(block, thread::STATUS, self.cpu.status());
        self.poke_in(block, thread::CAUSE, self.cpu.cop0[cop0::CAUSE]);
    }

    /// Goes on with the current thread.
    pub(crate) fn return_from_exception(&mut self) {
        let block = self.current_thread();
        for i in 1..32 {
            // Register 26 is what the way back runs over.
            if i != 26 {
                self.cpu.r[i as usize] = self.peek_in(block, thread::REGISTERS + 4 * i);
            }
        }
        self.cpu.hi = self.peek_in(block, thread::HI);
        self.cpu.lo = self.peek_in(block, thread::LO);
        let pc = self.peek_in(block, thread::PC);
        self.cpu.r[26] = pc;
        self.write_cop0(cop0::STATUS as u8, self.peek_in(block, thread::STATUS));
        self.cpu.pop_status();
        self.cpu.pc = pc;
        self.clock += 40;
    }

    /// Parts of functions behind a call into the program, and handlers.
    pub(crate) fn continue_function(&mut self, number: u32, pc: u32) {
        match number {
            stub::EXCEPTION => self.handle_exception(),
            stub::AFTER_CHECK => {
                let element = self.cpu.r[reg::S0 + 1];
                let handler = self.peek_in(element, 4);
                let result = self.cpu.r[reg::V0];
                if result != 0 && handler != 0 {
                    self.cpu.r[reg::A0] = result;
                    self.call(handler, stub::AFTER_HANDLER);
                } else {
                    self.next_handler();
                }
            }
            stub::AFTER_HANDLER => self.next_handler(),
            stub::AFTER_EVENT => {
                let sp = self.cpu.r[reg::SP];
                let [next, class, spec, back] =
                    [0x10, 0x14, 0x18, 0x1C].map(|offset| self.peek32(sp.wrapping_add(offset)));
                self.cpu.r[reg::SP] = sp.wrapping_add(0x20);
                self.cpu.r[reg::RA] = back;
                self.deliver_event(class, spec, next);
            }
            stub::SYSCALL => self.handle_syscall(),
            stub::DEFAULT_HANDLER => {
                self.push_return();
                self.cpu.r[reg::S0 + 2] = 0;
                self.default_handler();
            }
            stub::DEFAULT_NEXT => self.default_handler(),
            stub::RETURN_FROM_EXCEPTION => self.return_from_exception(),
            stub::UNRESOLVED => {
                let function = self.peek32(place::A_TABLE + 4 * 0x40);
                self.call(function, stub::RETURN_FROM_EXCEPTION);
            }
            stub::LOST => self.halt(pc),
            stub::PROGRAM_DONE => self.return_from_program(),
            stub::PORT_CHECK => {
                let waiting = self.waiting_interrupts();
                self.give(waiting & 1);
            }
            stub::PORT_HANDLER => self.handle_ports(),
            stub::PORT_NEXT => self.tell_about_card(),
            stub::AFTER_COMPARE => self.go_on_comparing(),
            stub::SET_PAD_OUTPUT => {
                for i in 0..4 {
                    self.poke32(place::PAD_OUTPUT + 4 * i as u32, self.arg(i));
                }
            }
            stub::ENABLE_PADS => self.poke32(place::PADS_ENABLED, 1),
            stub::DISABLE_PADS => self.poke32(place::PADS_ENABLED, 0),
            stub::TIMER_CHECK..=0x313 => {
                let bit = timer_line(number & 3);
                let waiting = self.waiting_interrupts();
                self.give(waiting >> bit & 1);
            }
            stub::TIMER_HANDLER..=0x317 => {
                self.push_return();
                self.cpu.r[reg::RA] = stub_address(stub::TIMER_DONE + (number & 3));
                self.deliver_event(0xF200_0000 | number & 3, 2, 0);
            }
            stub::TIMER_DONE..=0x31B => {
                self.pop_return();
                if self.peek32(place::TIMER_CLEARS + 4 * (number & 3)) != 0 {
                    self.poke_io(INTERRUPT_STATUS, !(1 << timer_line(number & 3)));
                    self.return_from_exception();
                }
            }
            _ => self.halt(pc),
        }
    }

    pub(crate) fn push_return(&mut self) {
        let sp = self.cpu.r[reg::SP].wrapping_sub(0x18);
        self.cpu.r[reg::SP] = sp;
        self.poke32(sp.wrapping_add(0x14), self.cpu.r[reg::RA]);
    }

    pub(crate) fn pop_return(&mut self) {
        let sp = self.cpu.r[reg::SP];
        self.cpu.pc = self.peek32(sp.wrapping_add(0x14));
        self.cpu.r[reg::SP] = sp.wrapping_add(0x18);
    }

    fn waiting_interrupts(&mut self) -> u32 {
        self.peek_io(INTERRUPT_STATUS) & self.peek_io(INTERRUPT_MASK)
    }

    /// The part of the exception handler that is not real code. That part has already saved
    /// four registers and used two of them.
    fn handle_exception(&mut self) {
        let block = self.current_thread();
        let [v0, v1] = [8, 12].map(|offset| self.peek_in(block, thread::REGISTERS + offset));
        self.cpu.r[reg::V0] = v0;
        self.cpu.r[reg::V1] = v1;
        let mut pc = self.cpu.cop0[cop0::EPC];
        // An interrupt in front of a GTE command lets it run, and must not run it again.
        let is_interrupt = self.cpu.cop0[cop0::CAUSE] & 0x7C == 0;
        if is_interrupt && self.peek32(pc) >> 25 == 0x25 {
            pc = pc.wrapping_add(4);
        }
        self.save_thread(block, pc);
        self.clock += 60;
        self.cpu.r[reg::SP] = place::EXCEPTION_STACK - 0x40;
        self.cpu.r[reg::S0] = 0;
        self.cpu.r[reg::S0 + 1] = self.peek32(self.peek32(place::CHAINS));
        self.run_handlers();
    }

    fn next_handler(&mut self) {
        self.cpu.r[reg::S0 + 1] = self.peek32(self.cpu.r[reg::S0 + 1]);
        self.run_handlers();
    }

    /// Goes through the handlers: priority in S0, element in S1.
    fn run_handlers(&mut self) {
        // Ends even if a program has tied the chain into a ring.
        for _ in 0..64 {
            let element = self.cpu.r[reg::S0 + 1];
            if element != 0 {
                let check = self.peek_in(element, 8);
                if check != 0 {
                    return self.call(check, stub::AFTER_CHECK);
                }
                self.cpu.r[reg::S0 + 1] = self.peek32(element);
                continue;
            }
            self.cpu.r[reg::S0] = self.cpu.r[reg::S0].wrapping_add(1);
            if self.cpu.r[reg::S0] >= 4 {
                break;
            }
            let chain = self.chain(self.cpu.r[reg::S0]);
            self.cpu.r[reg::S0 + 1] = self.peek32(chain);
        }
        let exit = self.peek32(place::EXIT);
        self.give(1);
        self.jump_far(exit);
    }

    /// Goes on where a `setjmp` buffer says.
    pub(crate) fn jump_far(&mut self, buffer: u32) {
        let load = |console: &Self, offset| console.peek32(buffer.wrapping_add(offset));
        self.cpu.pc = load(self, 0);
        self.cpu.r[reg::RA] = self.cpu.pc;
        self.cpu.r[reg::SP] = load(self, 4);
        self.cpu.r[reg::FP] = load(self, 8);
        for i in 0..8 {
            self.cpu.r[reg::S0 + i] = load(self, 0xC + 4 * i as u32);
        }
        self.cpu.r[reg::GP] = load(self, 0x2C);
    }

    fn handle_syscall(&mut self) {
        self.give(0);
        let block = self.current_thread();
        let cause = self.peek_in(block, thread::CAUSE) >> 2 & 31;
        if cause == exception::INTERRUPT {
            return;
        }
        if cause != exception::SYSCALL {
            self.cpu.r[reg::RA] = stub_address(stub::UNRESOLVED);
            return self.deliver_event(0xF000_0010, 0x1000, 0);
        }
        let register = |i: u32| block.wrapping_add(thread::REGISTERS + 4 * i);
        let pc = self.peek_in(block, thread::PC);
        self.poke_in(block, thread::PC, pc.wrapping_add(4));
        let status = self.peek_in(block, thread::STATUS);
        match self.peek32(register(4)) {
            0 => {}
            1 => {
                let was_on = status & 0x404 == 0x404;
                self.poke32(register(2), was_on.into());
                self.poke_in(block, thread::STATUS, status & !0x404);
            }
            2 => self.poke_in(block, thread::STATUS, status | 0x404),
            3 => {
                let next = self.peek32(register(5));
                self.poke32(register(2), 1);
                self.poke32(self.peek32(place::PROCESS), next);
            }
            _ => {
                self.cpu.r[reg::RA] = stub_address(stub::RETURN_FROM_EXCEPTION);
                return self.deliver_event(0xF000_0010, 0x4000, 0);
            }
        }
        self.return_from_exception();
    }

    /// Tells events about every interrupt, one after the other: the line is in S2.
    fn default_handler(&mut self) {
        let waiting = self.waiting_interrupts();
        loop {
            let line = self.cpu.r[reg::S0 + 2];
            let Some(class) = LINE_CLASSES.get(line as usize) else {
                break;
            };
            self.cpu.r[reg::S0 + 2] = line + 1;
            if waiting >> line & 1 != 0 {
                if self.peek32(place::AUTO_CLEARS + 4 * line) != 0 {
                    self.poke_io(INTERRUPT_STATUS, !(1 << line));
                }
                self.cpu.r[reg::RA] = stub_address(stub::DEFAULT_NEXT);
                return self.deliver_event(0xF000_0000 | class, 0x1000, 0);
            }
        }
        self.pop_return();
        self.give(0);
    }

    fn event_block(&self, handle: u32) -> Option<u32> {
        let n = handle & 0xFFFF;
        let count = (self.peek32(place::EVENTS + 4) / event::SIZE).min(MOST_EVENTS);
        (n < count).then(|| self.peek32(place::EVENTS).wrapping_add(n * event::SIZE))
    }

    /// Goes through the events from `first` on, and returns when all are done.
    pub(crate) fn deliver_event(&mut self, class: u32, spec: u32, first: u32) {
        self.cpu.pc = self.cpu.r[reg::RA];
        let mut n = first;
        while let Some(block) = self.event_block(n) {
            n += 1;
            self.clock += 8;
            if self.peek_in(block, event::STATUS) != event::BUSY
                || self.peek_in(block, event::CLASS) != class
                || self.peek_in(block, event::SPEC) != spec
            {
                continue;
            }
            if self.peek_in(block, event::MODE) != event::CALLS {
                self.poke_in(block, event::STATUS, event::READY);
                continue;
            }
            let function = self.peek_in(block, event::FUNCTION);
            if function != 0 {
                let sp = self.cpu.r[reg::SP].wrapping_sub(0x20);
                self.cpu.r[reg::SP] = sp;
                for (offset, value) in [
                    (0x10, n),
                    (0x14, class),
                    (0x18, spec),
                    (0x1C, self.cpu.r[reg::RA]),
                ] {
                    self.poke32(sp.wrapping_add(offset), value);
                }
                return self.call(function, stub::AFTER_EVENT);
            }
        }
    }

    /// Delivers an event to those who look for it, not to those who want to be called.
    pub(crate) fn mark_event(&mut self, class: u32, spec: u32) {
        let mut n = 0;
        while let Some(block) = self.event_block(n) {
            n += 1;
            if self.peek_in(block, event::STATUS) == event::BUSY
                && self.peek_in(block, event::CLASS) == class
                && self.peek_in(block, event::SPEC) == spec
                && self.peek_in(block, event::MODE) != event::CALLS
            {
                self.poke_in(block, event::STATUS, event::READY);
            }
        }
    }

    pub(crate) fn event_function(&mut self, number: u32, pc: u32) {
        let handle = self.arg(0);
        let block = self.event_block(handle);
        let status = block.map_or(event::FREE, |block| self.peek_in(block, event::STATUS));
        let set = |console: &mut Self, status| {
            if let Some(block) = block {
                console.poke_in(block, event::STATUS, status);
            }
        };
        match number {
            0x07 => return self.deliver_event(self.arg(0), self.arg(1), 0),
            0x20 => {
                let mut n = 0;
                while let Some(block) = self.event_block(n) {
                    n += 1;
                    if self.peek_in(block, event::STATUS) == event::READY
                        && self.peek_in(block, event::CLASS) == self.arg(0)
                        && self.peek_in(block, event::SPEC) == self.arg(1)
                        && self.peek_in(block, event::MODE) != event::CALLS
                    {
                        self.poke_in(block, event::STATUS, event::BUSY);
                    }
                }
            }
            0x08 => {
                let mut n = 0;
                while let Some(block) = self.event_block(n) {
                    if self.peek_in(block, event::STATUS) == event::FREE {
                        for (offset, value) in [
                            (event::CLASS, self.arg(0)),
                            (event::STATUS, event::DISABLED),
                            (event::SPEC, self.arg(1)),
                            (event::MODE, self.arg(2)),
                            (event::FUNCTION, self.arg(3)),
                        ] {
                            self.poke_in(block, offset, value);
                        }
                        return self.give(event::HANDLE | n);
                    }
                    n += 1;
                }
                return self.give(u32::MAX);
            }
            0x09 => set(self, event::FREE),
            0x0A => match status {
                event::READY => set(self, event::BUSY),
                event::BUSY => return self.wait_at(pc),
                _ => return self.give(0),
            },
            0x0B => {
                if status != event::READY {
                    return self.give(0);
                }
                set(self, event::BUSY);
            }
            0x0C if status != event::FREE => set(self, event::BUSY),
            0x0D if status != event::FREE => set(self, event::DISABLED),
            _ => {}
        }
        self.give(1);
    }

    pub(crate) fn thread_function(&mut self, number: u32) {
        let threads = self.peek32(place::THREADS);
        let count = (self.peek32(place::THREADS + 4) / thread::SIZE).min(MOST_THREADS);
        if number == 0x0E {
            for i in 0..count {
                let block = threads.wrapping_add(i * thread::SIZE);
                if self.peek32(block) == thread::FREE {
                    self.poke32(block, thread::USED);
                    self.poke_in(block, 4, 0x1000);
                    self.poke_in(block, thread::PC, self.arg(0));
                    for (register, value) in [
                        (reg::SP, self.arg(1)),
                        (reg::FP, self.arg(1)),
                        (reg::GP, self.arg(2)),
                    ] {
                        self.poke_in(block, thread::REGISTERS + 4 * register as u32, value);
                    }
                    return self.give(thread::HANDLE | i);
                }
            }
            return self.give(u32::MAX);
        }
        self.give(1);
        let i = self.arg(0) & 0xFFFF;
        if i >= count {
            return;
        }
        let block = threads.wrapping_add(i * thread::SIZE);
        if number == 0x0F {
            return self.poke32(block, thread::FREE);
        }
        // The way back takes the interrupt bits from where an exception leaves them.
        let status = self.cpu.status();
        self.cpu.cop0[cop0::STATUS] = status & !0x3F | status << 2 & 0x3F;
        self.save_thread(self.current_thread(), self.cpu.r[reg::RA]);
        self.poke32(self.peek32(place::PROCESS), block);
        self.return_from_exception();
    }

    pub(crate) fn timer_function(&mut self, number: u32) {
        let t = self.arg(0);
        let base = 0x1F80_1100 + 0x10 * (t & 3);
        self.give((t < 3).into());
        match number {
            0x02 if t < 3 => {
                let flags = self.arg(2);
                let mut mode = if flags & 0x10 == 0 { 0x48 } else { 0x49 };
                if flags & 1 == 0 {
                    mode |= 0x100;
                }
                if flags & 0x1000 != 0 {
                    mode |= 0x10;
                }
                self.poke_io(base + 4, 0);
                self.poke_io(base + 8, self.arg(1));
                self.poke_io(base + 4, mode);
            }
            0x03 if t < 3 => {
                let value = self.peek_io(base) & 0xFFFF;
                self.give(value);
            }
            0x04 | 0x05 => {
                let bit = 1 << timer_line(t & 3);
                let mask = self.peek_io(INTERRUPT_MASK);
                if number == 4 {
                    self.poke_io(INTERRUPT_MASK, mask | bit);
                } else {
                    self.poke_io(INTERRUPT_MASK, mask & !bit);
                    self.give(1);
                }
            }
            0x06 if t < 3 => self.poke_io(base, 0),
            _ => {}
        }
    }
}

/// The interrupt line of a timer; the fourth one counts pictures.
fn timer_line(timer: u32) -> u32 {
    if timer == 3 {
        0
    } else {
        4 + timer
    }
}

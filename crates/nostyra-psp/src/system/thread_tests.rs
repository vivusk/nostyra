//! Threads that wait for each other, with calls as a program makes them.

use super::*;
use crate::system::table::hash_of;

/// Somewhere in memory for what functions write.
const DATA: u32 = 0x0890_0000;

/// A console with a program that does nothing, and threads that nobody runs.
struct Desk {
    console: Console,
}

impl Desk {
    fn new() -> Self {
        // An ELF file with an empty description of the module, and one instruction.
        let mut file = b"\x7FELF\x01\x01\x01".to_vec();
        file.resize(16, 0);
        let place = 0x0880_4000;
        for word in [2 | 8 << 16, 1, place, 52, 0, 0, 52 | 32 << 16, 1, 0] {
            file.extend(u32::to_le_bytes(word));
        }
        for word in [1, 84, place, 84, 64, 64, 7, 4] {
            file.extend(u32::to_le_bytes(word));
        }
        file.resize(84 + 64, 0);
        let console = Console::with_program(file).expect("the program starts");
        Self { console }
    }

    fn thread(&mut self, priority: u32) -> u32 {
        let c = &mut self.console;
        let uid = c.create_thread([0; 32], 0x0880_4000, priority, 0x1000, 0);
        assert_eq!(c.start_thread(uid, 0, 0), 0);
        uid
    }

    /// Lets a thread run, whoever else could.
    fn become_thread(&mut self, uid: u32) {
        let number = self.number(uid);
        self.console.leave_thread();
        assert_eq!(self.console.kernel.threads[number].status, status::READY);
        self.console.kernel.current = number as u32;
        self.console.cpu = self.console.kernel.threads[number].cpu.clone();
    }

    fn number(&self, uid: u32) -> usize {
        self.console.thread(uid).expect("the thread is there")
    }

    fn running(&self) -> u32 {
        let current = self.console.kernel.current as usize;
        self.console
            .kernel
            .threads
            .get(current)
            .map_or(0, |thread| thread.uid)
    }

    fn waits(&self, uid: u32) -> bool {
        self.console.kernel.threads[self.number(uid)].status == status::WAITING
    }

    /// What the function returned that a thread has called.
    fn returned(&self, uid: u32) -> u32 {
        self.console.kernel.threads[self.number(uid)].cpu.r[reg::V0]
    }

    fn call(&mut self, name: &str, arguments: &[u32]) -> u32 {
        let c = &mut self.console;
        c.kernel.imports[0] = hash_of(name).expect("there is such a function");
        c.find_functions();
        c.cpu.r[reg::A0..reg::A0 + arguments.len()].copy_from_slice(arguments);
        c.call(0);
        c.cpu.r[reg::V0]
    }

    fn call_as(&mut self, uid: u32, name: &str, arguments: &[u32]) -> u32 {
        self.become_thread(uid);
        self.call(name, arguments)
    }

    /// Time passes, and what it brings happens.
    fn pass(&mut self, microseconds: u64) {
        self.console.clock += microseconds * MICROSECOND;
        self.console.check_deadlines();
        self.console.switch();
    }

    /// A callback of a thread that waits begins to run.
    fn begin_callback(&mut self, uid: u32, callback: u32) {
        self.console.notify(callback, 0);
        self.console.start_callbacks();
        assert!(!self.waits(uid));
    }
}

#[test]
fn a_turn_in_an_interrupt_keeps_the_registers_of_the_thread() {
    let mut desk = Desk::new();
    let (first, second) = (desk.thread(0x10), desk.thread(0x10));
    desk.become_thread(first);
    desk.console.cpu.r[16] = 0x1234;
    desk.console.cpu.pc = 0x0880_4010;
    desk.console.interrupt(Interrupt {
        entry: 0x0880_4020,
        arguments: [0; 3],
        alarm: 0,
    });
    desk.console.start_interrupt();
    desk.call("sceKernelRotateThreadReadyQueue", &[0x10]);
    desk.console.end_interrupt();
    desk.console.switch();
    assert_eq!(desk.running(), second);
    desk.call("sceKernelRotateThreadReadyQueue", &[0]);
    desk.console.switch();
    assert_eq!(desk.running(), first);
    let cpu = &desk.console.cpu;
    assert_eq!((cpu.pc, cpu.r[16]), (0x0880_4010, 0x1234));
}

#[test]
fn without_interrupts_no_time_passes_for_others() {
    let mut desk = Desk::new();
    let (low, high) = (desk.thread(0x30), desk.thread(0x10));
    desk.call_as(high, "sceKernelDelayThread", &[1000]);
    assert_eq!(desk.call_as(low, "sceKernelCpuSuspendIntr", &[]), 1);
    assert_eq!(desk.call("sceKernelCpuSuspendIntr", &[]), 0);
    desk.pass(5000);
    assert_eq!((desk.running(), desk.waits(high)), (low, true));
    desk.call("sceKernelCpuResumeIntr", &[1]);
    desk.pass(0);
    assert_eq!(desk.running(), high);
    // Who waits does not hold up the time.
    desk.call_as(low, "sceKernelCpuSuspendIntr", &[]);
    desk.call("sceKernelSleepThread", &[]);
    desk.call_as(high, "sceKernelDelayThread", &[1000]);
    desk.pass(5000);
    assert!(!desk.waits(high));
}

#[test]
fn what_happens_during_a_callback_is_seen_after_it() {
    for deletes in [false, true] {
        let mut desk = Desk::new();
        let (owner, waiter) = (desk.thread(0x20), desk.thread(0x20));
        let callback = desk.call_as(waiter, "sceKernelCreateCallback", &[0, 0x0880_4000, 0]);
        let mutex = desk.call_as(owner, "sceKernelCreateMutex", &[0, 0, 1, 0]);
        let semaphore = desk.call("sceKernelCreateSema", &[0, 0, 0, 1, 0]);
        if deletes {
            desk.call_as(waiter, "sceKernelWaitSemaCB", &[semaphore, 1, 0]);
        } else {
            desk.call_as(waiter, "sceKernelLockMutexCB", &[mutex, 1, 0]);
        }
        assert!(desk.waits(waiter));
        desk.begin_callback(waiter, callback);
        if deletes {
            desk.call_as(owner, "sceKernelDeleteSema", &[semaphore]);
        } else {
            desk.call_as(owner, "sceKernelUnlockMutex", &[mutex, 1]);
        }
        desk.become_thread(waiter);
        desk.console.cpu.r[reg::V0] = 0;
        desk.console.end_callback();
        assert!(!desk.waits(waiter));
        let expected = if deletes { errors::WAIT_DELETED } else { 0 };
        assert_eq!(desk.returned(waiter), expected);
        if !deletes {
            // It belongs to the waiter now.
            assert_eq!(
                desk.call_as(owner, "sceKernelTryLockMutex", &[mutex, 1]),
                errors::MUTEX_LOCKED
            );
        }
    }
}

#[test]
fn the_next_one_gets_what_the_first_one_gives_up() {
    for how in [
        "time",
        "sceKernelReleaseWaitThread",
        "sceKernelTerminateThread",
    ] {
        let mut desk = Desk::new();
        let (first, second, third) = (desk.thread(0x20), desk.thread(0x20), desk.thread(0x20));
        let semaphore = desk.call_as(third, "sceKernelCreateSema", &[0, 0, 1, 2, 0]);
        desk.console.write_word(DATA, 1000);
        desk.call_as(first, "sceKernelWaitSema", &[semaphore, 2, DATA]);
        desk.call_as(second, "sceKernelWaitSema", &[semaphore, 1, 0]);
        assert!(desk.waits(first) && desk.waits(second));
        if how == "time" {
            desk.pass(2000);
            assert_eq!(desk.returned(first), errors::WAIT_TIMEOUT);
        } else {
            desk.call_as(third, how, &[first]);
        }
        assert!(!desk.waits(first) && !desk.waits(second), "{how}");
        assert_eq!(desk.returned(second), 0);
        let left = desk.call_as(third, "sceKernelPollSema", &[semaphore, 1]);
        assert_eq!(left, errors::SEMAPHORE_ZERO);
    }
}

#[test]
fn nobody_waits_for_lists_that_are_gone() {
    for (wait, ends) in [
        ("sceGeDrawSync", "sceGeBreak"),
        ("sceGeListSync", "sceGeBreak"),
        ("sceGeListSync", "sceGeListDeQueue"),
    ] {
        let mut desk = Desk::new();
        let (draws, other) = (desk.thread(0x20), desk.thread(0x20));
        // It stops at once, and waits for more.
        let list = desk.call_as(draws, "sceGeListEnQueue", &[DATA, DATA, 0, 0]);
        let argument = if wait == "sceGeListSync" { list } else { 0 };
        desk.call(wait, &[argument, 0]);
        assert!(desk.waits(draws));
        let argument = if ends == "sceGeBreak" { 1 } else { list };
        desk.call_as(other, ends, &[argument, 0]);
        assert!(!desk.waits(draws), "{wait} {ends}");
    }
}

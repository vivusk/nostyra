//! Threads that wait for each other, with calls as a program makes them.

use super::*;
use crate::system::desk::{Desk, DATA};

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
        let mutex = desk.call_as(owner, "sceKernelCreateMutex", &[DATA, 0, 1, 0]);
        let semaphore = desk.call("sceKernelCreateSema", &[DATA, 0, 0, 1, 0]);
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
        let semaphore = desk.call_as(third, "sceKernelCreateSema", &[DATA, 0, 1, 2, 0]);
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

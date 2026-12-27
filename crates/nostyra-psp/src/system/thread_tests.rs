//! Threads that wait for each other, with calls as a program makes them.

use nostyra_core_kit::SavedState;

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
        let mut list = desk.call_as(draws, "sceGeListEnQueue", &[DATA, DATA, 0, 0]);
        if ends == "sceGeListDeQueue" {
            // Only one that has not begun can go.
            assert_eq!(desk.call(ends, &[list]), 0x8000_0021);
            assert_eq!(desk.call("sceGeListSync", &[list, 1]), 3);
            list = desk.call("sceGeListEnQueue", &[DATA + 64, 0, 0, 0]);
            assert_eq!(desk.call("sceGeListSync", &[list, 1]), 1);
        }
        let argument = if wait == "sceGeListSync" { list } else { 0 };
        desk.call(wait, &[argument, 0]);
        assert!(desk.waits(draws));
        let argument = if ends == "sceGeBreak" { 1 } else { list };
        desk.call_as(other, ends, &[argument, 0]);
        assert!(!desk.waits(draws), "{wait} {ends}");
        if ends == "sceGeListDeQueue" {
            assert_eq!(desk.call("sceGeListSync", &[list, 1]), 0x8000_0100);
        }
    }
}

/// Two lists per picture need all numbers within nine minutes. What is left of the first round
/// is in the way only in the second.
#[test]
fn numbers_of_lists_can_begin_again() {
    let mut desk = Desk::new();
    let end = [0x0F00_0000_u32, 0x0C00_0000].map(u32::to_le_bytes);
    desk.console.write_bytes(DATA, end.as_flattened());
    // Behind its end is the next one, which nobody has asked for.
    desk.console.write_bytes(DATA + 8, end.as_flattened());
    let mut last = 0;
    for _ in 0..0x2_0000 {
        let list = desk.call("sceGeListEnQueue", &[DATA, 0, 0, 0]);
        assert_ne!(list, last);
        last = list;
        assert_eq!(desk.console.list_state(list), Some(2));
        desk.console.clock = desk.console.kernel.drawn_at;
        desk.console.stop_list();
        assert_eq!(desk.console.list_state(list), Some(0));
        assert!(desk.console.first_list().is_none());
    }
}

/// As PPSSPP does it with the same calls.
#[test]
fn nobody_waits_for_lists_that_never_were() {
    const NO_LIST: u32 = 0x8000_0100;
    let mut desk = Desk::new();
    for list in [0, 1, u32::MAX] {
        for how in [0, 1] {
            assert_eq!(desk.call("sceGeListSync", &[list, how]), NO_LIST);
        }
        assert_eq!(desk.call("sceGeListDeQueue", &[list]), NO_LIST);
        assert_eq!(desk.call("sceGeListUpdateStallAddr", &[list, 0]), NO_LIST);
    }
    assert_eq!(desk.call("sceGeBreak", &[0]), 0x8000_0020);
    assert_eq!(desk.call("sceGeDrawSync", &[2]), 0x8000_0107);
}

/// When and how often is what PPSSPP does with the same calls.
#[test]
fn callbacks_hear_when_files_are_finished() {
    let mut desk = Desk::new();
    let thread = desk.thread(0x20);
    desk.become_thread(thread);
    desk.console.write_bytes(DATA, b"ms0:/A.BIN\0");
    let callback = desk.call("sceKernelCreateCallback", &[DATA, 0x0880_4000, 7]);
    let heard = |desk: &mut Desk| {
        let number = desk.number(thread);
        assert_eq!(desk.console.kernel.current as usize, number);
        let count = desk.call("sceKernelGetCallbackCount", &[callback]);
        desk.call("sceKernelCancelCallback", &[callback]);
        count
    };
    // A loaded state has no files that are open for writing.
    desk.call("sceIoOpen", &[DATA, 0x602, 0o777]);
    desk.pass(20_000);
    let file = desk.returned(thread);
    desk.become_thread(thread);
    assert_eq!(desk.call("sceIoClose", &[file]), 0);
    let file = desk.call("sceIoOpenAsync", &[DATA, 1, 0]);
    let tell =
        |desk: &mut Desk, file, callback| desk.call("sceIoSetAsyncCallback", &[file, callback, 5]);
    assert_eq!(tell(&mut desk, file, callback), 0);
    assert_eq!(heard(&mut desk), 0);
    // A state in between changes nothing.
    let mut state = vec![0; desk.console.state_size()];
    assert!(desk.console.save_state(&mut state) && desk.console.load_state(&state));
    desk.pass(20_000);
    assert_eq!(heard(&mut desk), 1);
    desk.pass(20_000);
    assert_eq!(heard(&mut desk), 0);
    // Not of what is finished already, but of everything that comes later.
    assert_eq!(tell(&mut desk, file, callback), 0);
    desk.pass(20_000);
    assert_eq!(heard(&mut desk), 0);
    desk.call("sceIoWaitAsync", &[file, 0]);
    for name in ["sceIoReadAsync", "sceIoLseek32Async", "sceIoCloseAsync"] {
        assert_eq!(desk.call(name, &[file, DATA, 0]), 0, "{name}");
        desk.pass(20_000);
        assert_eq!(desk.call("sceIoPollAsync", &[file, 0]), 0, "{name}");
        assert_eq!(heard(&mut desk), 1, "{name}");
    }
    assert_eq!(tell(&mut desk, file, callback), errors::BAD_FILE);

    // With interrupts off, everything is told that was finished in time.
    let file = desk.call("sceIoOpenAsync", &[DATA, 1, 0]);
    assert_eq!(tell(&mut desk, file, callback), 0);
    let finish = |desk: &mut Desk| {
        desk.console.clock += 20_000 * crate::clock::MICROSECOND;
        assert_eq!(desk.call("sceIoPollAsync", &[file, 0]), 0);
    };
    finish(&mut desk);
    assert_eq!(desk.call("sceIoReadAsync", &[file, DATA, 0]), 0);
    assert_eq!(heard(&mut desk), 1);
    finish(&mut desk);
    assert_eq!(desk.call("sceIoClose", &[file]), 0);
    assert_eq!(heard(&mut desk), 1);
    // But not what is still on its way when the file is closed.
    let file = desk.call("sceIoOpenAsync", &[DATA, 1, 0]);
    assert_eq!(tell(&mut desk, file, callback), 0);
    assert_eq!(desk.call("sceIoClose", &[file]), 0);
    desk.pass(20_000);
    assert_eq!(heard(&mut desk), 0);

    let file = desk.call("sceIoOpenAsync", &[DATA, 1, 0]);
    assert_eq!(tell(&mut desk, file, 0), errors::ILLEGAL_ARGUMENT);
}

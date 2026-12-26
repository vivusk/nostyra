//! What threads wait for each other with. The numbers that functions return, and who goes on
//! when, are those of PPSSPP for the same calls, if nothing else is said.

use super::desk::{Desk, DATA};
use super::errors;
use crate::cpu::reg;
use crate::system::Interrupt;

const NAME: u32 = DATA;
const RESULTS: u32 = DATA + 0x100;
const INFO: u32 = DATA + 0x200;
const FROM: u32 = DATA + 0x400;
const TO: u32 = DATA + 0x600;
const MESSAGES: u32 = DATA + 0x800;
const LOCK: u32 = DATA + 0xA00;

/// Two threads that may wait, and one that makes everything.
fn desk() -> (Desk, u32, u32, u32) {
    let mut desk = Desk::new();
    let uids = [0x20, 0x18, 0x11].map(|priority| desk.thread(priority));
    desk.console.write_bytes(NAME, b"name\0");
    let bytes: Vec<u8> = (1..=200).collect();
    desk.console.write_bytes(FROM, &bytes);
    desk.become_thread(uids[0]);
    (desk, uids[0], uids[1], uids[2])
}

impl Desk {
    /// What a function tells about something, behind its name.
    fn told<const N: usize>(&mut self, function: &str, uid: u32) -> [u32; N] {
        self.console.write_word(INFO, 4);
        assert_eq!(self.call(function, &[uid, INFO]), 0);
        let place = if function.contains("RunStatus") {
            4
        } else {
            36
        };
        std::array::from_fn(|i| self.console.read_word(INFO + place + 4 * i as u32))
    }

    fn word(&self, at: u32) -> u32 {
        self.console.read_word(at)
    }
}

#[test]
fn messages_stand_in_a_ring() {
    let message = |i: u32| MESSAGES + 16 * i;
    for (attributes, order) in [(0, [0, 1, 2, 3]), (0x400, [3, 1, 0, 2])] {
        let (mut desk, ..) = desk();
        let uid = desk.call("sceKernelCreateMbx", &[NAME, attributes, 0]);
        for (i, priority) in [5, 2, 5, 1].into_iter().enumerate() {
            desk.console.write_word(message(i as u32) + 4, priority);
            assert_eq!(desk.call("sceKernelSendMbx", &[uid, message(i as u32)]), 0);
        }
        let told = desk.told("sceKernelReferMbxStatus", uid);
        assert_eq!(told, [attributes, 0, 4, message(order[0])]);
        for i in order {
            assert_eq!(desk.call("sceKernelPollMbx", &[uid, RESULTS]), 0);
            assert_eq!(desk.word(RESULTS), message(i));
        }
        let empty = desk.call("sceKernelPollMbx", &[uid, RESULTS]);
        assert_eq!(empty, errors::MAILBOX_EMPTY);
        // They still point to the next one, and the last one to itself.
        let after = [order[1], order[2], order[3], order[3]];
        assert_eq!(order.map(|i| desk.word(message(i))), after.map(message));
    }
}

#[test]
fn a_message_goes_to_who_waits_for_it() {
    let (mut desk, main, low, high) = desk();
    let uid = desk.call("sceKernelCreateMbx", &[NAME, 0x100, 0]);
    desk.console.write_word(MESSAGES, 0xDEAD_BEEF);
    desk.call_as(low, "sceKernelReceiveMbx", &[uid, RESULTS, 0]);
    desk.call_as(high, "sceKernelReceiveMbx", &[uid, RESULTS + 4, 0]);
    desk.call_as(main, "sceKernelSendMbx", &[uid, MESSAGES]);
    assert!(desk.waits(low) && !desk.waits(high));
    assert_eq!(desk.word(RESULTS + 4), MESSAGES);
    assert_eq!(desk.word(MESSAGES), 0xDEAD_BEEF);
    desk.call("sceKernelCancelReceiveMbx", &[uid, RESULTS]);
    assert_eq!(desk.word(RESULTS), 1);
    assert_eq!(desk.returned(low), errors::WAIT_CANCELLED);
}

#[test]
fn damaged_messages_do_no_harm() {
    let (mut desk, ..) = desk();
    let uid = desk.call("sceKernelCreateMbx", &[NAME, 0x400, 0]);
    for i in 0..40_u32 {
        let message = MESSAGES + 16 * (i % 5);
        desk.console.write_word(message + 4, i * 7 % 11);
        assert_eq!(desk.call("sceKernelSendMbx", &[uid, message]), 0);
        desk.console
            .write_word(message, i.wrapping_mul(0x9E37_79B9));
        if i % 3 == 0 {
            assert_eq!(desk.call("sceKernelPollMbx", &[uid, RESULTS]), 0);
        }
    }
}

#[test]
fn a_pipe_keeps_the_order_of_bytes() {
    let (mut desk, main, first, second) = desk();
    let pipe = desk.call("sceKernelCreateMsgPipe", &[NAME, 2, 0, 64, 0]);
    let send =
        |from: u32, size: u32, how: u32, i: u32| [pipe, FROM + from, size, how, RESULTS + 4 * i, 0];
    let receive =
        |to: u32, size: u32, how: u32, i: u32| [pipe, TO + to, size, how, RESULTS + 4 * i, 0];
    desk.call("sceKernelTrySendMsgPipe", &send(0, 24, 0, 0));
    // Not enough room for all: it waits. The next one stands behind it, room or not.
    desk.call_as(first, "sceKernelSendMsgPipe", &send(24, 60, 0, 1));
    desk.call_as(second, "sceKernelSendMsgPipe", &send(84, 30, 1, 2));
    desk.become_thread(main);
    let room = |desk: &mut Desk| {
        let [_, _, free, senders, receivers] = desk.told("sceKernelReferMsgPipeStatus", pipe);
        [free, senders, receivers]
    };
    assert_eq!(room(&mut desk), [40, 2, 0]);
    let mut at = 0;
    for (size, free, senders) in [(10, 0, 2), (10, 0, 1), (60, 30, 0), (34, 64, 0)] {
        assert_eq!(
            desk.call("sceKernelTryReceiveMsgPipe", &receive(at, size, 1, 3)),
            0
        );
        assert_eq!(desk.word(RESULTS + 12), size);
        assert_eq!(room(&mut desk), [free, senders, 0]);
        at += size;
    }
    let bytes: Vec<u8> = (1..=114).collect();
    assert_eq!(desk.console.read_bytes(TO, 114), bytes);
    assert_eq!([desk.returned(first), desk.returned(second)], [0; 2]);
    assert_eq!([4, 8].map(|i| desk.word(RESULTS + i)), [60, 30]);
}

#[test]
fn bytes_go_directly_to_who_waits() {
    for size in [64, 0] {
        let (mut desk, main, first, second) = desk();
        let pipe = desk.call("sceKernelCreateMsgPipe", &[NAME, 2, 0, size, 0]);
        let send = |from: u32, size: u32, how: u32, i: u32| {
            [pipe, FROM + from, size, how, RESULTS + 4 * i, 0]
        };
        let receive =
            |to: u32, size: u32, how: u32, i: u32| [pipe, TO + to, size, how, RESULTS + 4 * i, 0];
        desk.call_as(first, "sceKernelReceiveMsgPipe", &receive(0, 40, 0, 1));
        desk.call_as(second, "sceKernelReceiveMsgPipe", &receive(40, 10, 0, 2));
        desk.become_thread(main);
        assert_eq!(desk.call("sceKernelTrySendMsgPipe", &send(0, 35, 0, 0)), 0);
        assert!(desk.waits(first) && desk.waits(second));
        desk.become_thread(main);
        assert_eq!(desk.call("sceKernelTrySendMsgPipe", &send(35, 30, 1, 0)), 0);
        assert!(!desk.waits(first) && !desk.waits(second));
        let taken = if size > 0 { 30 } else { 15 };
        assert_eq!(
            [0, 4, 8].map(|i| desk.word(RESULTS + i)),
            [taken, 40, 10],
            "{size}"
        );
        let bytes: Vec<u8> = (1..=50).collect();
        assert_eq!(desk.console.read_bytes(TO, 50), bytes);
    }
}

#[test]
fn a_pipe_refuses_what_can_not_be() {
    let (mut desk, ..) = desk();
    let pipe = desk.call("sceKernelCreateMsgPipe", &[NAME, 2, 0, 64, 0]);
    for (name, arguments, expected) in [
        (
            "TrySend",
            [pipe, FROM, 65, 0, RESULTS],
            errors::ILLEGAL_LENGTH,
        ),
        ("TrySend", [pipe, FROM, 5, 2, RESULTS], errors::ILLEGAL_MODE),
        (
            "TrySend",
            [pipe, FROM, u32::MAX, 0, RESULTS],
            errors::ILLEGAL_RANGE,
        ),
        ("TrySend", [pipe, FROM, 0, 0, RESULTS], 0),
        ("TryReceive", [pipe, TO, 1, 1, RESULTS], errors::PIPE_EMPTY),
        ("TryReceive", [1, TO, 1, 1, RESULTS], errors::UNKNOWN_PIPE),
    ] {
        let name = format!("sceKernel{name}MsgPipe");
        assert_eq!(desk.call(&name, &arguments), expected, "{arguments:x?}");
    }
    let bad = desk.call("sceKernelCreateMsgPipe", &[NAME, 2, 0x200, 64, 0]);
    assert_eq!(bad, errors::ILLEGAL_ATTRIBUTE);
}

#[test]
fn pieces_come_from_where_ppsspp_takes_them() {
    let (mut desk, ..) = desk();
    let pool = desk.call("sceKernelCreateVpl", &[NAME, 2, 0, 0x400, 0]);
    let mut places = Vec::new();
    let mut take = |desk: &mut Desk, size| {
        let result = desk.call("sceKernelTryAllocateVpl", &[pool, size, RESULTS]);
        assert_eq!(result, 0, "{size:x}");
        places.push(desk.word(RESULTS));
        places.clone()
    };
    for _ in 0..6 {
        take(&mut desk, 0x40);
    }
    let places = take(&mut desk, 8);
    let start = places[0] - 0x3B8;
    let free = |desk: &mut Desk, place| desk.call("sceKernelFreeVpl", &[pool, place]);
    assert_eq!(free(&mut desk, places[6]), 0);
    for i in [1, 3, 4] {
        assert_eq!(free(&mut desk, places[i]), 0);
    }
    let mut more = Vec::new();
    for size in [0x20, 0x40, 0x80, 0x18] {
        assert_eq!(
            desk.call("sceKernelTryAllocateVpl", &[pool, size, RESULTS]),
            0
        );
        more.push(desk.word(RESULTS) - start);
    }
    assert_eq!(more, [0x300, 0x2B8, 0x1C8, 0x1A8]);
    assert_eq!(free(&mut desk, places[0]), 0);
    assert_eq!(free(&mut desk, places[0]), errors::NO_PIECE);
    for i in [5, 2] {
        assert_eq!(free(&mut desk, places[i]), 0);
    }
    for expected in [0x3C8, 0x390] {
        desk.call("sceKernelTryAllocateVpl", &[pool, 0x30, RESULTS]);
        assert_eq!(desk.word(RESULTS) - start, expected);
    }
    let told = desk.told("sceKernelReferVplStatus", pool);
    assert_eq!(told, [0, 0x3E0, 0x258, 0]);
}

#[test]
fn pieces_never_overlap_and_all_come_back() {
    let (mut desk, ..) = desk();
    let pool = desk.call("sceKernelCreateVpl", &[NAME, 2, 0, 0x1000, 0]);
    let mut held: Vec<(u32, u32)> = Vec::new();
    let mut random = 1_u32;
    for _ in 0..4000 {
        random = random.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
        let size = random >> 24 | 1;
        if random & 0x100 != 0 {
            if desk.call("sceKernelTryAllocateVpl", &[pool, size, RESULTS]) == 0 {
                let place = desk.word(RESULTS);
                let apart =
                    |&(from, many): &(u32, u32)| from + many <= place || place + size <= from;
                assert!(held.iter().all(apart));
                desk.console.fill(place, size, 0xAA);
                held.push((place, size));
            }
        } else if !held.is_empty() {
            let (place, _) = held.swap_remove(random as usize % held.len());
            assert_eq!(desk.call("sceKernelFreeVpl", &[pool, place]), 0);
        }
        let used: u32 = held
            .iter()
            .map(|(_, size)| size.next_multiple_of(8) + 8)
            .sum();
        let [_, whole, free, _] = desk.told("sceKernelReferVplStatus", pool);
        assert_eq!(free, whole - used);
    }
    for (place, _) in held {
        desk.call("sceKernelFreeVpl", &[pool, place]);
    }
    let all = desk.call("sceKernelTryAllocateVpl", &[pool, 0xFD8, RESULTS]);
    assert_eq!(all, 0);
}

#[test]
fn a_damaged_pool_does_no_harm() {
    for seed in 1..200_u32 {
        let (mut desk, ..) = desk();
        let pool = desk.call("sceKernelCreateVpl", &[NAME, 2, 0, 0x100, 0]);
        let mut random = seed;
        let mut next = || {
            random = random.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
            random >> 8
        };
        let mut start = 0;
        for _ in 0..60 {
            desk.call("sceKernelTryAllocateVpl", &[pool, next() % 64 + 1, RESULTS]);
            start = start.max(desk.word(RESULTS));
            if start == 0 {
                continue;
            }
            let near = (start & !255) + (next() % 64 * 4);
            let value = [near, next(), u32::MAX, 0, 8, pool][next() as usize % 6];
            desk.console
                .write_word((start & !255) + (next() % 64 * 4), value);
            desk.call("sceKernelFreeVpl", &[pool, near]);
        }
    }
}

#[test]
fn nobody_gets_memory_before_those_who_wait() {
    let (mut desk, main, first, second) = desk();
    let pool = desk.call("sceKernelCreateVpl", &[NAME, 2, 0, 0x400, 0]);
    desk.call("sceKernelTryAllocateVpl", &[pool, 0x200, RESULTS]);
    let big = desk.word(RESULTS);
    desk.call_as(first, "sceKernelAllocateVpl", &[pool, 0x300, RESULTS, 0]);
    // This one would fit.
    desk.call_as(
        second,
        "sceKernelAllocateVpl",
        &[pool, 0x20, RESULTS + 4, 0],
    );
    assert!(desk.waits(first) && desk.waits(second));
    desk.call_as(main, "sceKernelFreeVpl", &[pool, big]);
    assert!(!desk.waits(first) && !desk.waits(second));
    assert_eq!(desk.word(RESULTS + 4) + 0x28, desk.word(RESULTS));
}

#[test]
fn what_is_made_must_be_right() {
    let (mut desk, ..) = desk();
    for (what, arguments, expected) in [
        ("Sema", [0, 0, 0, 1, 0], errors::ERROR),
        ("Sema", [NAME, 0x200, 0, 1, 0], errors::ILLEGAL_ATTRIBUTE),
        ("EventFlag", [0, 0, 0, 0, 0], errors::ERROR),
        (
            "EventFlag",
            [NAME, 0x100, 0, 0, 0],
            errors::ILLEGAL_ATTRIBUTE,
        ),
        ("Mutex", [NAME, 0x400, 0, 0, 0], errors::ILLEGAL_ATTRIBUTE),
        ("Mbx", [NAME, 0x200, 0, 0, 0], errors::ILLEGAL_ATTRIBUTE),
        ("Fpl", [0, 2, 0, 16, 1], errors::NO_MEMORY),
        ("Fpl", [NAME, 0, 0, 16, 1], errors::ILLEGAL_ARGUMENT),
        ("Fpl", [NAME, 2, 0x200, 16, 1], errors::ILLEGAL_ATTRIBUTE),
        ("Fpl", [NAME, 2, 0, 0, 1], errors::NO_CHUNK_SIZE),
        ("Vpl", [NAME, 9, 0, 0x400, 0], errors::ILLEGAL_ARGUMENT),
        (
            "Vpl",
            [NAME, 2, 0x8000, 0x400, 0],
            errors::ILLEGAL_ATTRIBUTE,
        ),
        ("Vpl", [NAME, 2, 0, 0, 0], errors::NO_CHUNK_SIZE),
        ("Vpl", [NAME, 2, 0, 0x7FFF_FFFF, 0], errors::NO_MEMORY),
    ] {
        let result = desk.call(&format!("sceKernelCreate{what}"), &arguments);
        assert_eq!(result, expected, "{what} {arguments:x?}");
    }
}

#[test]
fn both_kinds_of_mutexes_count() {
    for is_light in [false, true] {
        let (mut desk, main, other, _) = desk();
        let light = if is_light { "Lw" } else { "" };
        let name = |what: &str| format!("sceKernel{what}{light}Mutex");
        let create = |desk: &mut Desk, i: u32, attributes, count| {
            let at = LOCK + 32 * i;
            let all = [at, NAME, attributes, count, 0];
            let result = desk.call(&name("Create"), &all[usize::from(!is_light)..]);
            if is_light {
                (at, result)
            } else {
                (result, 0)
            }
        };
        let (once, _) = create(&mut desk, 0, 0, 0);
        let (often, _) = create(&mut desk, 1, 0x200, 0);
        let (bad, code) = create(&mut desk, 2, 0, 2);
        assert_eq!(if is_light { code } else { bad }, errors::ILLEGAL_COUNT);
        let codes = if is_light {
            [0xCC, 0xCF, 0xC4, 0xCD, 0xCE]
        } else {
            [0xC5, 0xC8, 0xC8, 0xC6, 0xC7]
        };
        let [not_mine, again, try_again, too_often, too_much] =
            codes.map(|code| 0x8002_0100 | code);
        for (what, uid, count, expected) in [
            ("Lock", once, 0, errors::ILLEGAL_COUNT),
            ("Lock", once, 2, errors::ILLEGAL_COUNT),
            ("Unlock", once, 1, not_mine),
            ("Lock", once, 1, 0),
            ("Lock", once, 1, again),
            ("TryLock", once, 1, try_again),
            ("Unlock", once, 2, errors::ILLEGAL_COUNT),
            ("Unlock", once, 1, 0),
            ("Lock", often, 0x7FFF_FFFF, 0),
            ("Lock", often, 1, too_often),
            ("Unlock", often, 0x7FFF_FFFE, 0),
            ("Unlock", often, 2, too_much),
        ] {
            let result = desk.call(&name(what), &[uid, count, 0]);
            assert_eq!(result, expected, "{light} {what} {count}");
        }
        desk.become_thread(other);
        assert_eq!(desk.call(&name("Unlock"), &[often, 1]), not_mine);
        let locked = desk.call(&name("TryLock"), &[often, 1]);
        assert_eq!(locked, errors::MUTEX_LOCKED);
        desk.call(&name("Lock"), &[often, 3, 0]);
        assert!(desk.waits(other));
        desk.call_as(main, &name("Unlock"), &[often, 1]);
        assert!(!desk.waits(other));
        desk.call_as(main, &name("Lock"), &[often, 1, 0]);
        assert!(desk.waits(main));
        // Only the system's own ones come back from a thread that is gone.
        desk.call_as(other, "sceKernelExitThread", &[0]);
        assert_eq!(desk.waits(main), is_light);
    }
}

#[test]
fn a_timer_has_its_own_time() {
    let (mut desk, main, other, _) = desk();
    let timer = desk.call("sceKernelCreateVTimer", &[NAME, 0]);
    let entry = 0x0880_4000;
    desk.call("sceKernelSetVTimerTimeWide", &[timer, 0, 500, 0]);
    let goal = [timer, 0, 300, 0, entry, 0x77];
    desk.call("sceKernelSetVTimerHandlerWide", &goal);
    desk.call_as(other, "sceKernelSleepThread", &[]);
    desk.become_thread(main);
    desk.pass(1000);
    assert_eq!(desk.call("sceKernelGetVTimerTimeWide", &[timer]), 500);
    assert_eq!(desk.call("sceKernelStartVTimer", &[timer]), 0);
    assert_eq!(desk.call("sceKernelStartVTimer", &[timer]), 1);
    let mut called = Vec::new();
    for _ in 0..40 {
        desk.pass(50);
        desk.console.start_interrupt();
        if !desk.console.kernel.in_interrupt {
            continue;
        }
        let [uid, goal, time, common] = [0, 1, 2, 3].map(|i| desk.console.cpu.r[reg::A0 + i]);
        assert_eq!((uid, common), (timer, 0x77));
        called.push((desk.word(goal), desk.word(time) / 10 * 10));
        desk.console.cpu.r[reg::V0] = if called.len() < 4 { 400 } else { 0 };
        desk.console.end_interrupt();
    }
    // It lags behind at first, but nobody is called without a pause.
    let goals: Vec<u32> = called.iter().map(|&(goal, _)| goal).collect();
    assert_eq!(goals, [300, 700, 1100, 1500]);
    assert!(called.windows(2).all(|pair| pair[1].1 - pair[0].1 >= 250));
    assert_eq!(desk.call("sceKernelStopVTimer", &[timer]), 1);
    let stopped = desk.call("sceKernelGetVTimerTimeWide", &[timer]);
    desk.pass(1000);
    assert_eq!(desk.call("sceKernelGetVTimerTimeWide", &[timer]), stopped);
    let [is_on, base, _, time, _, goal, _, entry, common] =
        desk.told("sceKernelReferVTimerStatus", timer);
    assert_eq!([is_on, base, time, goal], [0, 0, stopped, 1500]);
    assert_eq!([entry, common], [0, 0x77]);
    desk.call("sceKernelDeleteVTimer", &[timer]);
    let gone = desk.call("sceKernelStartVTimer", &[timer]);
    assert_eq!(gone, errors::UNKNOWN_TIMER);
}

#[test]
fn a_timer_that_is_gone_calls_nobody() {
    let (mut desk, ..) = desk();
    let timer = desk.call("sceKernelCreateVTimer", &[NAME, 0]);
    let goal = [timer, 0, 300, 0, 0x0880_4000, 0];
    desk.call("sceKernelSetVTimerHandlerWide", &goal);
    desk.call("sceKernelStartVTimer", &[timer]);
    desk.pass(500);
    assert_eq!(desk.console.kernel.interrupt_count, 1);
    desk.call("sceKernelDeleteVTimer", &[timer]);
    assert_eq!(desk.console.kernel.interrupt_count, 0);
}

#[test]
fn who_is_suspended_does_not_run() {
    let (mut desk, main, other, third) = desk();
    desk.call_as(other, "sceKernelDelayThread", &[1000]);
    desk.call_as(third, "sceKernelSleepThread", &[]);
    desk.become_thread(main);
    assert_eq!(desk.call("sceKernelSuspendThread", &[other]), 0);
    let again = desk.call("sceKernelSuspendThread", &[other]);
    assert_eq!(again, errors::SUSPENDED);
    let me = desk.call("sceKernelSuspendThread", &[0]);
    assert_eq!(me, errors::ILLEGAL_THREAD);
    let told = desk.told("sceKernelReferThreadRunStatus", other);
    assert_eq!(told, [12, 0x18, 2, other]);
    desk.pass(3000);
    assert!(!desk.waits(other));
    assert_eq!(desk.running(), main);
    let [state] = desk.told("sceKernelReferThreadRunStatus", other);
    assert_eq!(state, 8);
    let count = desk.call("sceKernelGetThreadmanIdList", &[66, TO, 4, RESULTS]);
    assert_eq!((count, desk.word(TO)), (1, other));
    assert_eq!(desk.call("sceKernelResumeThread", &[other]), 0);
    desk.pass(0);
    assert_eq!(desk.running(), other);
}

#[test]
fn checksums_are_those_of_the_standards() {
    let (mut desk, ..) = desk();
    desk.console.write_bytes(FROM, b"abc");
    let hex = |bytes: Vec<u8>| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
    for (kind, size, expected) in [
        ("Md5", 16, "900150983cd24fb0d6963f7d28e17f72"),
        ("Sha1", 20, "a9993e364706816aba3e25717850c26c9cd0d89d"),
    ] {
        desk.call(&format!("sceKernelUtils{kind}Digest"), &[FROM, 3, TO]);
        assert_eq!(hex(desk.console.read_bytes(TO, size)), expected);
        // The same in parts, with more than one block.
        let (context, data) = (DATA + 0x4000, DATA + 0x5000);
        let bytes: Vec<u8> = (0..1000).map(|i| (i * 7 % 251) as u8).collect();
        desk.console.write_bytes(data, &bytes);
        desk.call(&format!("sceKernelUtils{kind}Digest"), &[data, 1000, TO]);
        desk.call(&format!("sceKernelUtils{kind}BlockInit"), &[context]);
        let mut at = data;
        for part in [1, 62, 1, 64, 200, 672] {
            let name = format!("sceKernelUtils{kind}BlockUpdate");
            desk.call(&name, &[context, at, part]);
            at += part;
        }
        let name = format!("sceKernelUtils{kind}BlockResult");
        desk.call(&name, &[context, TO + 32]);
        let [whole, parts] = [TO, TO + 32].map(|at| desk.console.read_bytes(at, size));
        assert_eq!(whole, parts);
    }
}

impl Desk {
    fn end_callback(&mut self, uid: u32) {
        self.become_thread(uid);
        self.console.cpu.r[reg::V0] = 0;
        self.console.end_callback();
    }
}

/// While a thread that waits runs its callback, others go on with the pipe. After it the
/// thread gets what is its own. All of this was tried in PPSSPP.
#[test]
fn pipes_do_not_forget_who_runs_a_callback() {
    for size in [64, 0] {
        for deletes in [false, true] {
            let (mut desk, main, waiter, other) = desk();
            let pipe = desk.call("sceKernelCreateMsgPipe", &[NAME, 2, 0, size, 0]);
            let arguments = [NAME, 0x0880_4000, 0];
            let callback = desk.call_as(waiter, "sceKernelCreateCallback", &arguments);
            desk.call("sceKernelReceiveMsgPipeCB", &[pipe, TO, 4, 0, RESULTS, 0]);
            desk.begin_callback(waiter, callback);
            if deletes {
                desk.call_as(main, "sceKernelDeleteMsgPipe", &[pipe]);
                desk.end_callback(waiter);
                assert_eq!(desk.returned(waiter), errors::WAIT_DELETED);
            } else {
                desk.call_as(other, "sceKernelSendMsgPipe", &[pipe, FROM, 4, 0, 0, 0]);
                desk.end_callback(waiter);
                // Later bytes do not get past the first ones.
                desk.call_as(main, "sceKernelTrySendMsgPipe", &[pipe, FROM + 4, 4, 0, 0]);
                assert_eq!(desk.console.read_bytes(TO, 4), [1, 2, 3, 4]);
                assert_eq!((desk.returned(waiter), desk.word(RESULTS)), (0, 4));
            }
            assert!(!desk.waits(waiter), "{size} {deletes}");
        }
    }
    // The other way round: there is room when the callback ends.
    let (mut desk, main, waiter, _) = desk();
    let pipe = desk.call("sceKernelCreateMsgPipe", &[NAME, 2, 0, 16, 0]);
    desk.call("sceKernelTrySendMsgPipe", &[pipe, FROM, 16, 0, 0]);
    let arguments = [NAME, 0x0880_4000, 0];
    let callback = desk.call_as(waiter, "sceKernelCreateCallback", &arguments);
    desk.call("sceKernelSendMsgPipeCB", &[pipe, FROM + 16, 8, 0, 0, 0]);
    desk.begin_callback(waiter, callback);
    desk.call_as(main, "sceKernelTryReceiveMsgPipe", &[pipe, TO, 16, 0, 0]);
    desk.end_callback(waiter);
    assert!(!desk.waits(waiter));
}

#[test]
fn important_threads_get_past_others_at_a_pool() {
    let (mut desk, main, less, more) = desk();
    let pool = desk.call("sceKernelCreateVpl", &[NAME, 2, 0x100, 0x200, 0]);
    let sizes = desk.told::<4>("sceKernelReferVplStatus", pool);
    desk.call_as(main, "sceKernelTryAllocateVpl", &[pool, 0x80, TO]);
    desk.call_as(less, "sceKernelAllocateVpl", &[pool, sizes[1], TO + 4, 0]);
    assert!(desk.waits(less));
    desk.call_as(more, "sceKernelAllocateVpl", &[pool, 0x40, TO + 8, 0]);
    assert!(desk.waits(less) && !desk.waits(more));
    assert_ne!(desk.word(TO + 8), 0);
}

/// The picture and the graphics engine call the program, too, and are nobody's alarm.
#[test]
fn nobody_forgets_what_is_not_an_alarm() {
    for name in ["CancelAlarm", "DeleteVTimer", "CancelVTimerHandler"] {
        let (mut desk, ..) = desk();
        desk.console.interrupt(Interrupt {
            entry: 0x0880_4000,
            arguments: [0; 3],
            alarm: 0,
        });
        desk.call(&format!("sceKernel{name}"), &[0]);
        assert_eq!(desk.console.kernel.interrupt_count, 1, "{name}");
    }
}

#[test]
fn many_timers_at_once_are_all_heard() {
    let (mut desk, ..) = desk();
    let mut calls = std::collections::BTreeMap::new();
    for _ in 0..40 {
        let timer = desk.call("sceKernelCreateVTimer", &[NAME, 0]);
        let arguments = [timer, 0, 1000, 0, 0x0880_4000, 0];
        desk.call("sceKernelSetVTimerHandlerWide", &arguments);
        desk.call("sceKernelStartVTimer", &[timer]);
        calls.insert(timer, 0);
    }
    for _ in 0..200 {
        desk.pass(100);
        desk.console.start_interrupt();
        while desk.console.kernel.in_interrupt {
            let timer = desk.console.cpu.r[reg::A0];
            *calls.get_mut(&timer).expect("a timer") += 1;
            desk.console.cpu.r[reg::V0] = 1000;
            desk.console.end_interrupt();
            desk.console.start_interrupt();
        }
    }
    assert!(calls.values().all(|&count| count > 10), "{calls:?}");
}

#[test]
fn more_arguments_than_there_is_stack_do_no_harm() {
    let (mut desk, main, ..) = desk();
    let thread = desk.call(
        "sceKernelCreateThread",
        &[NAME, 0x0880_4000, 0x30, 0x1000, 0, 0],
    );
    let result = desk.call_as(main, "sceKernelStartThread", &[thread, u32::MAX - 3, FROM]);
    assert_eq!(result, 0);
    let number = desk.number(thread);
    let thread = &desk.console.kernel.threads[number];
    assert!(thread.cpu.r[reg::SP] >= thread.stack);
}

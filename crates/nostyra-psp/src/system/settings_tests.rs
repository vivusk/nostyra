//! What programs set and ask for, and what they are told about their threads. The numbers are
//! those of PPSSPP for the same calls.

use super::desk::{Desk, DATA};
use super::errors;

const NAME: u32 = DATA;
const INFO: u32 = DATA + 0x100;
const CONTEXT: u32 = DATA + 0x1000;

fn desk() -> (Desk, u32) {
    let mut desk = Desk::new();
    let uid = desk.thread(0x20);
    desk.console.write_bytes(NAME, b"name\0");
    desk.become_thread(uid);
    (desk, uid)
}

impl Desk {
    fn info<const N: usize>(&self) -> [u32; N] {
        std::array::from_fn(|i| self.console.read_word(INFO + 4 * i as u32))
    }

    /// The arguments of the calls that wait for their turn.
    fn calls(&mut self) -> Vec<[u32; 3]> {
        let kernel = &mut self.console.kernel;
        let count = std::mem::take(&mut kernel.interrupt_count) as usize;
        let calls = kernel.interrupts[..count].iter();
        calls.map(|interrupt| interrupt.arguments).collect()
    }
}

#[test]
fn settings_are_kept_and_wrong_ones_refused() {
    let (mut desk, _) = desk();
    assert_eq!(desk.call("sceCtrlSetSamplingCycle", &[5555]), 0);
    assert_eq!(desk.call("sceCtrlSetSamplingCycle", &[0]), 5555);
    assert_eq!(desk.call("sceCtrlSetSamplingCycle", &[5554]), 0x8000_01FE);
    assert_eq!(desk.call("sceCtrlSetSamplingMode", &[1]), 0);
    assert_eq!(desk.call("sceCtrlSetSamplingMode", &[2]), 0x8000_0107);
    desk.call("sceCtrlGetSamplingMode", &[INFO]);
    desk.call("sceCtrlGetIdleCancelThreshold", &[INFO + 4, INFO + 8]);
    assert_eq!(desk.info(), [1, u32::MAX, u32::MAX]);
    desk.call("sceKernelSetCompiledSdkVersion", &[0x0606_0010]);
    let version = desk.call("sceKernelGetCompiledSdkVersion", &[]);
    assert_eq!(version, 0x0606_0010);
    desk.call("sceDisplayAdjustAccumulatedHcount", &[1000]);
    assert_eq!(desk.call("sceDisplayGetAccumulatedHcount", &[]), 1000);
}

#[test]
fn threads_come_and_go_with_events() {
    let (mut desk, own) = desk();
    let register = "sceKernelRegisterThreadEventHandler";
    let all = desk.call(register, &[NAME, 0xFFFF_FFF0, 15, 0x0880_4000, 7]);
    let one = desk.call(register, &[NAME, own, 15, 0x0880_4000, 8]);
    assert!((all as i32) > 0 && (one as i32) > 0);
    assert_eq!(
        desk.call(register, &[NAME, own, 16, 0x0880_4000, 8]),
        errors::ILLEGAL_EVENTS
    );
    let uid = desk.call("sceKernelCreateThread", &[NAME, 0x0880_4000, 0x30, 4096, 0]);
    assert_eq!(desk.call("sceKernelStartThread", &[uid, 0, 0]), 0);
    assert_eq!(desk.call("sceKernelTerminateThread", &[uid]), 0);
    assert_eq!(desk.call("sceKernelDeleteThread", &[uid]), 0);
    let events = [1, 2, 4, 8].map(|event| [event, uid, 7]);
    assert_eq!(desk.calls(), events);
    let release = "sceKernelReleaseThreadEventHandler";
    assert_eq!(desk.call(release, &[all]), 0);
    assert_eq!(desk.call(release, &[all]), errors::UNKNOWN_EVENT_HANDLER);
}

const POOL: &str = "sceKernelCreateTlspl";
const GET: &str = "sceKernelGetTlsAddr";

#[test]
fn each_thread_has_a_block_of_its_own() {
    let (mut desk, first) = desk();
    let second = desk.thread(0x18);
    let pool = desk.call(POOL, &[NAME, 2, 0, 10, 3, 0]);
    let block = desk.call(GET, &[pool]);
    desk.console.write_word(block, 77);
    assert_eq!(desk.call(GET, &[pool]), block);
    assert_eq!(desk.console.read_word(block), 77);
    assert_eq!(desk.call_as(second, GET, &[pool]), block + 12);
    assert_eq!(desk.call("sceKernelTerminateThread", &[first]), 0);
    // The next one is taken first, and a block that was free in between is empty again.
    let third = desk.thread(0x10);
    assert_eq!(desk.call_as(third, GET, &[pool]), block + 24);
    let fourth = desk.thread(0x10);
    assert_eq!(desk.call_as(fourth, GET, &[pool]), block);
    assert_eq!(desk.console.read_word(block), 0);
    assert_eq!(desk.call(GET, &[0x7777]), 0);
}

#[test]
fn threads_wait_for_blocks_that_others_have() {
    for (attributes, order) in [(0, [0, 1, 2]), (0x100, [2, 1, 0])] {
        let (mut desk, first) = desk();
        let pool = desk.call(POOL, &[NAME, 2, attributes, 32, 1, 0]);
        let block = desk.call(GET, &[pool]);
        let others = [0x1E, 0x1D, 0x1C].map(|priority| desk.thread(priority));
        for uid in others {
            desk.call_as(uid, GET, &[pool]);
            assert!(desk.waits(uid));
        }
        desk.console.write_word(INFO, 60);
        desk.call_as(first, "sceKernelReferTlsplStatus", &[pool, INFO]);
        assert_eq!(desk.console.read_word(INFO + 56), 3);
        assert_eq!(desk.call("sceKernelFreeTlspl", &[pool]), 0);
        // Who gives it back, and who ends, both make room.
        let [one, two, three] = order.map(|i| others[i]);
        assert!(!desk.waits(one) && desk.waits(two) && desk.waits(three));
        assert_eq!(desk.returned(one), block);
        desk.call_as(first, "sceKernelTerminateDeleteThread", &[one]);
        assert!(!desk.waits(two) && desk.waits(three));
        desk.call_as(two, "sceKernelExitThread", &[0]);
        assert_eq!(desk.returned(three), block);
    }
}

#[test]
fn pools_of_blocks_refuse_what_they_can_not_do() {
    let (mut desk, first) = desk();
    let options = |desk: &mut Desk, alignment| {
        desk.console.write_word(INFO, 8);
        desk.console.write_word(INFO + 4, alignment);
        desk.call(POOL, &[NAME, 2, 0, 20, 2, INFO])
    };
    assert_eq!(options(&mut desk, 3), errors::ILLEGAL_ARGUMENT);
    let pool = options(&mut desk, 64);
    let block = desk.call(GET, &[pool]);
    let second = desk.thread(0x18);
    assert_eq!(desk.call_as(second, GET, &[pool]), block + 64);
    // It stays as long as somebody has a block.
    let delete = "sceKernelDeleteTlspl";
    assert_eq!(desk.call(delete, &[pool]), 0x8002_01D2);
    desk.call("sceKernelFreeTlspl", &[pool]);
    desk.call_as(first, "sceKernelFreeTlspl", &[pool]);
    assert_eq!(desk.call(delete, &[pool]), 0);
    assert_eq!(desk.call(delete, &[pool]), errors::UNKNOWN_LOCALS);
    for (arguments, error) in [
        ([0, 2, 0, 32, 1, 0], errors::NO_MEMORY),
        ([NAME, 0, 0, 32, 1, 0], errors::ILLEGAL_ARGUMENT),
        ([NAME, 1, 0, 32, 1, 0], errors::NOT_CLOSED),
        ([NAME, 2, 0x8000, 32, 1, 0], errors::ILLEGAL_ATTRIBUTE),
        ([NAME, 2, 0, 0, 1, 0], errors::NO_CHUNK_SIZE),
        ([NAME, 2, 0, 0x7FFF_FFFF, 2, 0], errors::NO_CHUNK_SIZE),
    ] {
        assert_eq!(desk.call(POOL, &arguments), error);
    }
    for _ in 0..16 {
        assert!((desk.call(POOL, &[NAME, 2, 0, 32, 1, 0]) as i32) > 0);
    }
    assert_eq!(desk.call(POOL, &[NAME, 2, 0, 32, 1, 0]), 0x8002_01D1);
}

#[test]
fn a_large_block_costs_time() {
    let (mut desk, _) = desk();
    let size = 0x0010_0000;
    let pool = desk.call(POOL, &[NAME, 2, 0, size, 1, 0]);
    let before = desk.console.clock;
    assert_ne!(desk.call(GET, &[pool]), 0);
    assert!(desk.console.clock - before > u64::from(size));
}

#[test]
fn a_thread_ends_only_once() {
    let (mut desk, own) = desk();
    let handler = [NAME, 0xFFFF_FFF0, 4, 0x0880_4000, 0];
    desk.call("sceKernelRegisterThreadEventHandler", &handler);
    let other = desk.thread(0x30);
    let (end, status) = ("sceKernelTerminateThread", "sceKernelGetThreadExitStatus");
    assert_eq!(desk.call(end, &[other]), 0);
    assert_eq!(desk.calls(), [[4, other, 0]]);
    assert_eq!(desk.call(end, &[other]), 0x8002_01A2);
    assert_eq!(desk.call(status, &[other]), 0x8002_01AC);
    let delete = "sceKernelTerminateDeleteThread";
    for uid in [0, own] {
        assert_eq!(desk.call(end, &[uid]), 0x8002_0197);
        assert_eq!(desk.call(delete, &[uid]), 0x8002_0197);
    }
    assert_eq!(desk.call(delete, &[other]), 0);
    assert_eq!(desk.call(delete, &[other]), errors::UNKNOWN_THREAD);
    assert!(desk.calls().is_empty());
}

#[test]
fn many_events_leave_room_for_others() {
    let (mut desk, _) = desk();
    for i in 0..40 {
        let handler = [NAME, 0xFFFF_FFF0, 15, 0x0880_4000, i];
        desk.call("sceKernelRegisterThreadEventHandler", &handler);
    }
    desk.call("sceKernelCreateThread", &[NAME, 0x0880_4000, 0x30, 4096, 0]);
    let engine = super::Interrupt {
        entry: 0x0880_5000,
        arguments: [1, 2, 3],
        alarm: 0,
    };
    desk.console.interrupt(engine);
    assert_eq!(desk.calls().last(), Some(&engine.arguments));
}

#[test]
fn cancelled_waits_see_the_bits() {
    let (mut desk, first) = desk();
    let flag = desk.call("sceKernelCreateEventFlag", &[NAME, 0, 0, 0]);
    let second = desk.thread(0x18);
    desk.call_as(second, "sceKernelWaitEventFlag", &[flag, 8, 0, INFO, 0]);
    assert!(desk.waits(second));
    desk.call_as(first, "sceKernelCancelEventFlag", &[flag, 6, 0]);
    assert_eq!(desk.returned(second), errors::WAIT_CANCELLED);
    assert_eq!(desk.console.read_word(INFO), 6);
}

#[test]
fn memory_of_the_system_has_one_owner() {
    let (mut desk, first) = desk();
    let [lock, attempt, unlock] =
        ["Lock", "TryLock", "Unlock"].map(|what| format!("scePowerVolatileMem{what}"));
    assert_eq!(desk.call(&lock, &[0, INFO, INFO + 4]), 0);
    assert_eq!(desk.info(), [0x0840_0000, 0x0040_0000]);
    assert_eq!(desk.call(&attempt, &[0, INFO + 8, 0]), 0x802B_0200);
    let second = desk.thread(0x18);
    desk.call_as(second, &lock, &[0, INFO + 8, 0]);
    assert!(desk.waits(second));
    assert_eq!(desk.console.read_word(INFO + 8), 0);
    assert_eq!(desk.call_as(first, &unlock, &[0]), 0);
    assert_eq!(desk.returned(second), 0);
    assert_eq!(desk.console.read_word(INFO + 8), 0x0840_0000);
    assert_eq!(desk.call(&unlock, &[0]), 0);
    assert_eq!(desk.call(&unlock, &[0]), errors::SEMAPHORE_OVERFLOW);
    assert_eq!(desk.call(&lock, &[1, 0, 0]), errors::ILLEGAL_MODE_VALUE);
}

#[test]
fn a_silent_microphone_takes_its_time() {
    let (mut desk, own) = desk();
    let (at_once, waits) = ("sceAudioInput", "sceAudioInputBlocking");
    desk.console.write_bytes(INFO, &[7; 130]);
    assert_eq!(desk.call(at_once, &[64, 44_100, INFO]), 64);
    assert_eq!(desk.console.read_word(INFO + 124), 0);
    assert_eq!(desk.console.read_word(INFO + 128), 0x0707);
    desk.call(waits, &[256, 44_100, INFO]);
    assert!(desk.waits(own));
    desk.pass(5700);
    assert!(desk.waits(own));
    desk.pass(200);
    assert_eq!((desk.waits(own), desk.returned(own)), (false, 256));
    for (arguments, error) in [
        ([255, 44_100, INFO], errors::BAD_SOUND_LENGTH),
        ([0, 44_100, INFO], errors::BAD_SOUND_LENGTH),
        ([256, 12_345, INFO], errors::BAD_SOUND_RATE),
        ([256, 44_100, 0], u32::MAX),
    ] {
        assert_eq!(desk.call(waits, &arguments), error);
    }
}

#[test]
fn the_picture_engine_goes_back_to_what_was_saved() {
    let (mut desk, _) = desk();
    let state = |desk: &Desk| {
        let state = &desk.console.bus.ge.state;
        (state.regs, state.world, state.bones)
    };
    let ge = &mut desk.console.bus.ge;
    ge.state.regs[0x55] = 0x12_3456;
    ge.state.world[3] = 1.5;
    ge.state.bones[7][11] = -2.0;
    ge.set_cursors([0x0890_0000, 0x0891_0000]);
    let before = state(&desk);
    assert_eq!(desk.call("sceGeSaveContext", &[CONTEXT]), 0);
    let ge = &mut desk.console.bus.ge;
    ge.state.regs[0x55] = 0;
    ge.state.world[3] = 0.0;
    ge.state.bones[7][11] = 0.0;
    ge.set_cursors([0; 2]);
    assert_eq!(desk.call("sceGeRestoreContext", &[CONTEXT]), 0);
    assert!(state(&desk) == before);
    assert_eq!(desk.console.bus.ge.cursors(), [0x0890_0000, 0x0891_0000]);
    assert_eq!(desk.call("sceGeGetMtx", &[8, INFO]), 0);
    assert_eq!(desk.info::<4>()[3], 1.5_f32.to_bits() >> 8);
    assert_eq!(desk.call("sceGeGetMtx", &[12, INFO]), errors::ILLEGAL_INDEX);
}

/// A list in two pieces takes as long as in one, but the engine does not wait for the program
/// to be ready: what it did in between counts.
#[test]
fn lists_in_pieces_take_their_time() {
    const COMMANDS: u32 = 4000;
    const END: u32 = CONTEXT + 4 * COMMANDS;
    let time_after = |pause: Option<u64>| {
        let (mut desk, _) = desk();
        desk.console.fill(CONTEXT, 4 * COMMANDS, 0);
        desk.console.write_word(END, 0x0F00_0000);
        desk.console.write_word(END + 4, 0x0C00_0000);
        let stall = if pause.is_some() { CONTEXT + 8000 } else { 0 };
        let list = desk.call("sceGeListEnQueue", &[CONTEXT, stall, u32::MAX, 0]);
        if let Some(pause) = pause {
            assert_eq!(desk.call("sceGeDrawSync", &[1]), 3);
            desk.pass(pause);
            desk.call("sceGeListUpdateStallAddr", &[list, 0]);
        }
        assert_eq!(desk.call("sceGeDrawSync", &[1]), 2);
        let kernel = &desk.console.kernel;
        (kernel.drawn_at - desk.console.clock) / crate::clock::MICROSECOND
    };
    let whole = time_after(None);
    assert!((20..=24).contains(&whole), "{whole}");
    assert!(whole - time_after(Some(0)) <= 2);
    assert!((whole / 2 - 1..=whole / 2 + 1).contains(&time_after(Some(1000))));
}

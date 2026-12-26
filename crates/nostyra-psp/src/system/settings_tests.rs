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

#[test]
fn each_thread_has_a_block_of_its_own() {
    let (mut desk, first) = desk();
    let second = desk.thread(0x18);
    let pool = desk.call("sceKernelCreateTlspl", &[NAME, 2, 0, 10, 2, 0]);
    let get = "sceKernelGetTlsAddr";
    let block = desk.call(get, &[pool]);
    desk.console.write_word(block, 77);
    assert_eq!(desk.call(get, &[pool]), block);
    assert_eq!(desk.console.read_word(block), 77);
    assert_eq!(desk.call_as(second, get, &[pool]), block + 12);
    let third = desk.thread(0x10);
    assert_eq!(desk.call_as(third, get, &[pool]), 0);
    // A block that was free in between is empty again.
    assert_eq!(desk.call("sceKernelTerminateThread", &[first]), 0);
    assert_eq!(desk.call(get, &[pool]), block);
    assert_eq!(desk.console.read_word(block), 0);
    assert_eq!(desk.call("sceKernelDeleteTlspl", &[pool]), 0);
    assert_eq!(desk.call(get, &[pool]), 0);
}

#[test]
fn blocks_of_memory_are_found_by_their_number() {
    let (mut desk, _) = desk();
    let allocate = "sceKernelAllocMemoryBlock";
    let before = desk.call("sceKernelTotalFreeMemSize", &[]);
    let uid = desk.call(allocate, &[NAME, 1, 1000, 0]);
    assert_eq!(desk.call("sceKernelGetMemoryBlockPtr", &[uid, INFO]), 0);
    let [address] = desk.info();
    let after = desk.call("sceKernelTotalFreeMemSize", &[]);
    assert_eq!((address % 256, before - after), (0, 1024));
    assert_eq!(desk.call("sceKernelFreeMemoryBlock", &[uid]), 0);
    assert_eq!(desk.call("sceKernelTotalFreeMemSize", &[]), before);
    for (arguments, error) in [
        ([0, 0, 256, 0], errors::ERROR),
        ([NAME, 2, 256, 0], errors::ILLEGAL_CHUNK),
        ([NAME, 0, 0x1000_0000, 0], errors::ILLEGAL_SIZE),
    ] {
        assert_eq!(desk.call(allocate, &arguments), error);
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

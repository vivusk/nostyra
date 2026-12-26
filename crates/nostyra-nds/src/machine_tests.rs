//! Both processors, memory, DMA and timing, with small programs in machine code.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{Machine, SavedState};

use crate::console::{Console, ARM7, ARM9};
use crate::interrupts::line;
use crate::state_tests::{run, state, Random, LOAD_ROM};
use crate::video::LINE_TIME;

const CODE9: u32 = 0x0200_0000;
const CODE7: u32 = 0x0210_0000;
/// Where the tests put their programs.
const PROGRAM: u32 = 0x0200_1000;
const FOREVER: u32 = 0xEAFF_FFFE;
const DTCM_AT: u32 = 0x027E_0000;

/// Both processors run in circles, without interrupts.
pub fn quiet() -> Console {
    let mut console = Console::start(LOAD_ROM).unwrap();
    for (core, pc) in console.cores.iter_mut().zip([CODE9, CODE7]) {
        core.interrupts.enabled = 0;
        core.cpu.set_cpsr(0xDF);
        core.cpu.thumb = false;
        core.pc = pc;
    }
    put(&mut console, CODE9, &[FOREVER]);
    put(&mut console, CODE7, &[FOREVER]);
    console
}

fn put(console: &mut Console, at: u32, words: &[u32]) {
    for (address, word) in (at..).step_by(4).zip(words) {
        console.store_any::<ARM9, 4>(address, word.to_le_bytes(), 0);
    }
}

fn word(console: &mut Console, at: u32) -> u32 {
    u32::from_le_bytes(console.load_any::<ARM9, 4>(at, 0).0)
}

/// Runs one processor alone.
fn go<const SIDE: usize>(console: &mut Console, pc: u32, cycles: u64) {
    let core = &mut console.cores[SIDE];
    core.pc = pc;
    core.stop_at = core.clock + cycles;
    console.run::<SIDE>();
}

/// Runs the ARM9 alone, again whenever it has stopped before the time.
fn run_on(console: &mut Console, pc: u32, cycles: u64) {
    console.cores[ARM9].pc = pc;
    let end = console.cores[ARM9].clock + cycles;
    console.next_event = console.next_event.max(end + 1);
    while console.cores[ARM9].clock < end {
        console.run_until::<ARM9>(end);
    }
}

/// The same console after a trip through a state.
fn reloaded(console: &mut Console) -> Console {
    let saved = state(console);
    let mut copy = Console::start(LOAD_ROM).unwrap();
    assert!(copy.load_state(&saved));
    copy
}

fn place_dtcm(console: &mut Console, at: u32) {
    console.cores[ARM9].cpu.r[0] = at | 0xA;
    console.coprocessor(0xEE09_0F11);
}

#[test]
fn thumb_block_loads_keep_a_loaded_base() {
    let mut console = quiet();
    put(&mut console, 0x0201_0000, &[0x1111_1111, 0x2222_2222]);
    // ldmia r0!, {r0, r1}; b .
    put(&mut console, PROGRAM, &[0xE7FE_C803]);
    for core in &mut console.cores {
        core.cpu.thumb = true;
        core.cpu.r[0] = 0x0201_0000;
    }
    go::<ARM9>(&mut console, PROGRAM, 50);
    go::<ARM7>(&mut console, PROGRAM, 50);
    for core in &console.cores {
        assert_eq!(core.cpu.r[..2], [0x1111_1111, 0x2222_2222]);
    }
}

#[test]
fn transfers_take_the_time_of_the_processor_that_starts_them() {
    // r0: DMA channel 0, r1 to r3: source, target, control.
    let with_block = [0xE880_000E, FOREVER];
    let with_words = [0xE580_1000, 0xE580_2004, 0xE580_3008, FOREVER];
    for program in [&with_block[..], &with_words] {
        for side in [ARM9, ARM7] {
            let mut console = quiet();
            put(&mut console, PROGRAM, program);
            let core = &mut console.cores[side];
            core.cpu.r[..4].copy_from_slice(&[0x0400_00B0, 0x0220_0000, 0x0230_0000, 0x8400_2000]);
            let before = core.clock;
            if side == ARM9 {
                go::<ARM9>(&mut console, PROGRAM, 200);
            } else {
                go::<ARM7>(&mut console, PROGRAM, 200);
            }
            // Main memory: at least four cycles for each of the 8192 words.
            let time = console.cores[side].clock - before;
            assert!(time > 4 * 8192, "side {side}: {time}");
        }
    }
}

#[test]
fn a_talking_processor_keeps_up_with_the_other() {
    let mut console = quiet();
    // str r2, [r0]; subs r1, r1, #1; bne: to IPCSYNC, which ends the turn every time.
    put(
        &mut console,
        CODE7,
        &[0xE580_2000, 0xE251_1001, 0x1AFF_FFFC, FOREVER],
    );
    console.cores[ARM7].cpu.r[..2].copy_from_slice(&[0x0400_0180, u32::MAX]);
    for _ in 0..4 {
        run(&mut console, 1, false);
        let [nine, seven] = [ARM9, ARM7].map(|side| console.cores[side].clock);
        assert!(nine.abs_diff(seven) < LINE_TIME, "{nine} {seven}");
    }
}

#[test]
fn a_processor_sees_what_the_other_one_wrote_a_little_earlier() {
    let mut console = quiet();
    console.run_frame();
    // The ARM7: str r2, [r0]
    put(&mut console, CODE7, &[0xE580_2000, FOREVER]);
    console.cores[ARM7].pc = CODE7;
    console.cores[ARM7].cpu.r[..3].copy_from_slice(&[0x0220_0000, 0, 7]);
    // The ARM9 some hundred cycles later: subs r1, r1, #1; bne; ldr r3, [r0]
    let read_later = [0xE251_1001, 0x1AFF_FFFD, 0xE590_3000, FOREVER];
    put(&mut console, PROGRAM, &read_later);
    let core = &mut console.cores[ARM9];
    core.pc = PROGRAM;
    core.cpu.r[..4].copy_from_slice(&[0x0220_0000, 15, 0, 0]);
    console.run_frame();
    assert_eq!(console.cores[ARM9].cpu.r[3], 7);
}

#[test]
fn a_sleeping_processor_wakes_at_the_time_of_the_call() {
    const SYNC_CALLS: u32 = 1 << 14;
    for (caller, sleeper, rounds) in [(ARM9, ARM7, 20), (ARM7, ARM9, 60)] {
        let mut console = quiet();
        console.run_frame();
        let start = console.earlier_clock();
        // subs r1, r1, #1; bne; str r2, [r0]: calls through IPCSYNC after a while.
        let call = [0xE251_1001, 0x1AFF_FFFD, 0xE580_2000, FOREVER];
        put(&mut console, PROGRAM, &call);
        let core = &mut console.cores[caller];
        core.pc = PROGRAM;
        core.cpu.r[..3].copy_from_slice(&[0x0400_0180, rounds, 1 << 13]);
        console.ipc.sync[sleeper] = SYNC_CALLS as u16;
        console.cores[sleeper].interrupts.enabled = line::IPC_SYNC;
        console.halt(sleeper);
        let mut now = console.earlier_clock();
        while console.cores[sleeper].waits {
            now = console.take_turns(now);
            assert!(now < console.next_event, "nobody called");
        }
        let [called, woke] = [caller, sleeper].map(|side| console.cores[side].clock);
        assert!(called > start + 300, "side {caller} called at {called}");
        assert!(woke.abs_diff(called) < 20, "{woke} instead of {called}");
    }
}

/// A capture writes over the page in which the ARM7 runs, in the middle of its instruction.
#[test]
fn captured_sound_may_hit_the_running_program() {
    let mut console = quiet();
    console.kept.power7 = 1;
    let at = 0x0380_1000;
    // ldr r3, [r0]; subs r1, r1, #1; bne
    for (i, opcode) in [0xE590_3000u32, 0xE251_1001, 0x1AFF_FFFC, FOREVER]
        .into_iter()
        .enumerate()
    {
        console.store_any::<ARM7, 4>(at + 4 * i as u32, opcode.to_le_bytes(), 0);
    }
    let now = console.cores[ARM7].clock;
    for (offset, value) in [(0x500, 0x807F), (0x510, at), (0x514, 0x40), (0x508, 0x80)] {
        console.write_io(ARM7, 0x0400_0000 + offset, value, !0, now);
    }
    let core = &mut console.cores[ARM7];
    core.cpu.r[..2].copy_from_slice(&[0x0400_0500, 100_000]);
    core.pc = at;
    run(&mut console, 2, false);
}

#[test]
fn tightly_coupled_memory_lies_above_shared_memory() {
    let mut console = quiet();
    // Where the console's own start-up leaves it.
    assert_eq!(console.memory.map.dtcm_base, 0x0300_0000);
    put(&mut console, 0x0300_3F00, &[0xDDDD_DDDD]);
    assert_eq!(word(&mut console, 0x0300_3F00), 0xDDDD_DDDD);
    assert_eq!(word(&mut reloaded(&mut console), 0x0300_3F00), 0xDDDD_DDDD);
    for bank in [0, 2, 3] {
        console.write_io(ARM9, 0x0400_0244, bank << 24, 0xFF00_0000, 0);
        assert_eq!(word(&mut console, 0x0300_3F00), 0xDDDD_DDDD, "{bank}");
    }
    // Over video memory, too.
    place_dtcm(&mut console, 0x0600_0000);
    console.write_io(ARM9, 0x0400_0240, 0x81, 0xFF, 0);
    assert_eq!(word(&mut console, 0x0600_3F00), 0xDDDD_DDDD);
}

#[test]
fn moved_tightly_coupled_memory_leaves_nothing_behind() {
    let mut console = quiet();
    for old in [0x0B00_0000, 0x0400_0000] {
        place_dtcm(&mut console, old);
        put(&mut console, old + 0x130, &[0xDDDD_DDDD]);
        place_dtcm(&mut console, DTCM_AT);
        let seen = word(&mut console, old + 0x130);
        assert_ne!(seen, 0xDDDD_DDDD, "{old:X}");
        assert_eq!(word(&mut reloaded(&mut console), old + 0x130), seen);
        // Loading a state makes good what was wrong before.
        let good = state(&mut console);
        place_dtcm(&mut console, old);
        assert!(console.load_state(&good));
        assert_eq!(word(&mut console, old + 0x130), seen, "{old:X}");
    }
}

/// `n` moves by 1 in the position mode; gives where that ends.
fn moves(n: u32, control: Option<u32>) -> (i32, Console) {
    let mut console = quiet();
    run(&mut console, 2, false);
    let mut list = vec![0x10, 1, 0x15];
    for _ in 0..n {
        list.extend([0x1C, 0x1000, 0, 0]);
    }
    put(&mut console, 0x0220_0000, &list);
    let count = list.len() as u32;
    let registers = &mut console.cores[ARM9].cpu.r;
    if let Some(control) = control {
        // stmia r0, {r1-r3}; ldr r3, [r0, #8]; tst r3, #1 << 31; bne; mov r4, #1
        let start = [0x0400_00B0, 0x0220_0000, 0x0400_0400, control | count, 0];
        registers[..5].copy_from_slice(&start);
        let wait = [
            0xE880_000E,
            0xE590_3008,
            0xE313_0102,
            0x1AFF_FFFC,
            0xE3A0_4001,
            FOREVER,
        ];
        put(&mut console, PROGRAM, &wait);
    } else {
        // ldr r3, [r1], #4; str r3, [r0]; subs r2, r2, #1; bne
        registers[..3].copy_from_slice(&[0x0400_0400, 0x0220_0000, count]);
        let copy = [0xE491_3004, 0xE580_3000, 0xE252_2001, 0x1AFF_FFFB, FOREVER];
        put(&mut console, PROGRAM, &copy);
    }
    console.cores[ARM9].pc = PROGRAM;
    run(&mut console, 10, false);
    (console.gx.matrices.clip().0[12] >> 12, console)
}

/// The geometry FIFO holds back a transfer that is longer than it has room.
#[test]
fn long_transfers_wait_for_the_geometry_engine() {
    const NOW: u32 = 0x8440_0000;
    for n in [10, 100, 500, 1000, 3000] {
        assert_eq!(moves(n, None).0, n as i32, "by the processor");
        assert_eq!(moves(n, Some(NOW | 7 << 27)).0, n as i32, "geometry DMA");
        let (seen, console) = moves(n, Some(NOW));
        assert_eq!(seen, n as i32, "immediate DMA");
        assert_eq!(console.cores[ARM9].cpu.r[4], 1, "the DMA ends");
    }
}

/// While the engine waits for the next picture, so does the transfer, and a state of that
/// moment goes on in the same way.
#[test]
fn a_transfer_can_wait_for_the_next_picture() {
    let mut console = quiet();
    run(&mut console, 1, false);
    let mut list = vec![0x50, 0];
    list.extend([0x12, 0].repeat(3000));
    list.extend([0x10, 1, 0x15, 0x1C, 7 << 12, 0, 0]);
    put(&mut console, 0x0220_0000, &list);
    let core = &mut console.cores[ARM9];
    let control = 0x8440_0000 | list.len() as u32;
    core.cpu.r[..4].copy_from_slice(&[0x0400_00B0, 0x0220_0000, 0x0400_0400, control]);
    core.pc = PROGRAM;
    // stmia r0, {r1-r3}; add r4, r4, #1; b -1
    core.cpu.r[4] = 0;
    put(
        &mut console,
        PROGRAM,
        &[0xE880_000E, 0xE284_4001, 0xEAFF_FFFD],
    );
    console.cores[ARM9].stop_at = u64::MAX;
    go::<ARM9>(&mut console, PROGRAM, 20_000);
    assert_eq!(console.cores[ARM9].cpu.r[4], 0, "the processor goes on");
    let mut copy = reloaded(&mut console);
    for console in [&mut console, &mut copy] {
        run(console, 3, false);
        assert_eq!(console.gx.matrices.clip().0[12] >> 12, 7);
        assert_ne!(console.cores[ARM9].cpu.r[4], 0);
    }
    assert!(state(&mut console) == state(&mut copy));
}

/// STRD writes two words to the FIFO even if the first one fills it.
#[test]
fn double_words_reach_the_geometry_fifo_whole() {
    // One of both numbers makes it full with a first word.
    for fills in [0, 1] {
        let mut console = quiet();
        run(&mut console, 1, false);
        // The command of VTX_16 with STR, its two parameters with STRD: 130 times, so that
        // the FIFO is full once. All words are the same: without one of them, the next
        // command would end up as a parameter.
        let program = [0xE580_4000, 0xE1C0_20F0, 0xE251_1001, 0x1AFF_FFFB, FOREVER];
        put(&mut console, PROGRAM, &program);
        let now = console.cores[ARM9].clock;
        for word in [0x10, 0, 0x15, 0x10, 1, 0x15] {
            console.write_gx(0x400, word, now);
        }
        // Nothing is worked off before the next picture.
        console.write_gx(0x540, 0, now);
        for _ in 0..fills {
            console.write_gx(0x4A4, 0, now);
        }
        let core = &mut console.cores[ARM9];
        core.cpu.r[..5].copy_from_slice(&[0x0400_0400, 130, 0x23, 0x23, 0x23]);
        core.pc = PROGRAM;
        run(&mut console, 3, false);
        assert_eq!(console.cores[ARM9].cpu.r[1], 0);
        let now = console.cores[ARM9].clock;
        for word in [0x1C, 7 << 12, 0, 0] {
            console.write_gx(0x400, word, now);
        }
        run(&mut console, 2, false);
        assert_eq!(console.gx.matrices.clip().0[12] >> 12, 7, "{fills}");
    }
}

/// Start mode 3 of the ARM9: once at the beginning of every line of the picture.
#[test]
fn a_transfer_can_start_with_each_line() {
    let mut console = quiet();
    run(&mut console, 1, false);
    let now = console.cores[ARM9].clock;
    let control = 1 << 31 | 3 << 27 | 1 << 26 | 1 << 25 | 1;
    for (offset, value) in [(0, 0x0220_0000), (4, 0x0230_0000), (8, control)] {
        console.write_dma(ARM9, offset, value, !0, now);
    }
    let source: Vec<u32> = (1..=400).collect();
    put(&mut console, 0x0220_0000, &source);
    put(&mut console, 0x0230_0000, &[0; 400]);
    run(&mut console, 1, false);
    let copied = (0..400).map(|i| word(&mut console, 0x0230_0000 + 4 * i));
    assert_eq!(copied.filter(|&word| word != 0).count(), 192);
}

#[test]
fn a_timer_taken_out_of_a_chain_goes_on_from_there() {
    let mut console = quiet();
    let timers = &mut console.timers[ARM9];
    timers.write(1, 0x0084_0000, !0, 0);
    let now = 2 * 0x1234;
    timers.overflow(now);
    timers.write(1, 0x0080_0000, 0xFFFF_0000, now);
    assert_eq!(timers.read(1, now) & 0xFFFF, 0);
    assert_eq!(timers.read(1, now + 20) & 0xFFFF, 10);
}

#[test]
fn a_long_wait_of_the_bios_survives_a_state() {
    let mut console = quiet();
    run(&mut console, 5, false);
    console.cores[ARM7].cpu.r[0] = u32::MAX;
    let pc = console.cores[ARM7].pc;
    console.software_interrupt::<ARM7>(3, pc);
    let saved = state(&mut console);
    assert!(state(&mut reloaded(&mut console)) == saved);
}

/// Interrupts that are allowed for a few instructions only are taken there.
#[test]
fn interrupts_are_taken_as_soon_as_they_are_allowed() {
    let mut console = quiet();
    let core = &mut console.cores[ARM9];
    core.cpu.set_cpsr(0x9F);
    core.interrupts.master = true;
    core.interrupts.enabled = 1 << 3;
    core.interrupts.requests = 1 << 3;
    // msr cpsr_c, #0x1F; nop; nop; msr cpsr_c, #0x9F
    let program = [0xE321_F01F, 0xE1A0_0000, 0xE1A0_0000, 0xE321_F09F, FOREVER];
    put(&mut console, PROGRAM, &program);
    console.cores[ARM9].pc = PROGRAM;
    let end = console.cores[ARM9].clock + 300;
    console.next_event = console.next_event.max(end + 1);
    while console.cores[ARM9].clock < end {
        console.run_until::<ARM9>(end);
    }
    assert_eq!(console.cores[ARM9].cpu.mode, crate::cpu::IRQ);
}

/// The memory under a running program is exchanged: what was decoded there belongs to the
/// other half.
#[test]
fn exchanged_memory_is_decoded_anew() {
    let mut console = quiet();
    place_dtcm(&mut console, DTCM_AT);
    let give = |console: &mut Console, bank: u32| {
        console.write_io(ARM9, 0x0400_0244, bank << 24, 0xFF00_0000, 0);
    };
    for (bank, add) in [(2, 0xE282_2001), (1, 0xE282_2C01)] {
        give(&mut console, bank);
        // strb r1, [r0]; add r2, r2, #1 or #0x100; bx lr
        put(&mut console, 0x0300_0000, &[0xE5C0_1000, add, 0xE12F_FF1E]);
    }
    for (target, wanted) in [(0x0400_0247, 0x100), (0x0220_0000, 1), (0x0400_0247, 0x100)] {
        give(&mut console, 2);
        let registers = &mut console.cores[ARM9].cpu.r;
        registers[..3].copy_from_slice(&[target, 1, 0]);
        registers[14] = CODE9;
        go::<ARM9>(&mut console, 0x0300_0000, 1000);
        let next = console.cores[ARM9].pc;
        go::<ARM9>(&mut console, next, 1000);
        assert_eq!(console.cores[ARM9].cpu.r[2], wanted);
    }
}

/// Pokemon HeartGold hides return addresses this way, and leaves its program if they lie
/// somewhere else.
#[test]
fn a_stored_program_counter_is_late_but_its_address_is_not() {
    let mut console = quiet();
    // str pc, [pc]
    put(&mut console, CODE9, &[0xE58F_F000, FOREVER, 1, 2, 3]);
    go::<ARM9>(&mut console, CODE9, 100);
    let words = [8, 12].map(|at| word(&mut console, CODE9 + at));
    assert_eq!(words, [CODE9 + 12, 2]);
}

#[test]
fn the_bias_changes_at_the_time_of_the_call() {
    let mut console = quiet();
    run(&mut console, 1, false);
    console.audio.clear();
    console.cores[ARM7].cpu.r[0] = 1;
    console.software_interrupt::<ARM7>(8, 0x0380_1234);
    // Not after the many samples up to a time that is really an address.
    assert!(console.audio.len() < 200, "{}", console.audio.len());
    assert_eq!(console.sound.bias, 0x200);
}

/// The clock chip forgets what it said, which may come from the computer.
#[test]
fn the_time_of_the_computer_does_not_stay_in_the_clock_chip() {
    let [first, second] = [1_700_000_000, 1_800_000_000].map(|host| {
        let mut console = quiet();
        console.rtc.set_host_time(Some(host));
        console.rtc.write(0x72, 0);
        console.rtc.write(0x76, 0);
        for bit in 0..8 {
            let data = 0xA6 >> bit & 1;
            console.rtc.write(0x74 | data, 0);
            console.rtc.write(0x76 | data, 0);
        }
        console.rtc.write(0x72, 0);
        state(&mut console)
    });
    assert!(first == second);
}

/// Numbers that no game uses, and that a damaged one may use.
#[test]
fn numbers_out_of_all_bounds_do_no_harm() {
    let mut console = quiet();
    run(&mut console, 1, false);
    let side = if console.owns_card(ARM9) { ARM9 } else { ARM7 };
    console.write_card(side, 0x1A8, 0xFFFF_FFB7, !0, 0);
    console.write_card(side, 0x1AC, 0xFF, !0, 0);
    console.write_card(side, 0x1A4, 0xA100_0000, !0, 0);
    console.take_card_word(side, 1 << 30);

    let mut all = [0x8000_0000; 32];
    for command in [
        0x10, 0x16, 0x18, 0x18, 0x40, 0x23, 0x22, 0x28, 0x21, 0x72, 0x70, 0x71,
    ] {
        for mode in 0..4 {
            all[0] = mode;
            console.gx.run(0x10, &all);
            for value in [0x8000_0000, 0x7FFF_7FFF, 0xFFFF_FFFF] {
                all.fill(value);
                console.gx.run(command, &all);
            }
        }
    }
}

#[test]
fn a_damaged_radio_does_no_harm() {
    let mut random = Random(5);
    let good = state(&mut quiet());
    // The radio comes last.
    let first = good.len() - 0x2361;
    for round in 0..60 {
        let mut bad = good.clone();
        for byte in &mut bad[first..] {
            if random.next().is_multiple_of(3) {
                *byte = if round % 2 == 0 {
                    0xFF
                } else {
                    random.next() as u8
                };
            }
        }
        let mut console = Console::start(LOAD_ROM).unwrap();
        assert!(console.load_state(&bad));
        for offset in (0..0x260).step_by(2) {
            console.read_radio(0x0480_8000 + offset, 2, 1 << 26);
        }
        for offset in (0..0x260).step_by(2) {
            console.write_radio(0x0480_8000 + offset, &[0xFF, 0xFF], 1 << 26);
        }
        console.radio_event();
    }
}

/// The address is that of the instruction + 8 + r1, also if the register is moved or taken away.
#[test]
fn a_stored_program_counter_with_a_register_offset() {
    // str pc, [pc, r1]; str pc, [pc, r1, lsl #1]; str pc, [pc, -r1]; strb pc, [pc, r1]
    let stores = [
        (0xE78F_F001, 0x10, 0x18, u32::MAX),
        (0xE78F_F081, 0x08, 0x18, u32::MAX),
        (0xE70F_F001, 0x08, 0x00, u32::MAX),
        (0xE7CF_F001, 0x10, 0x18, 0xFF),
    ];
    for (opcode, offset, target, mask) in stores {
        for side in [ARM9, ARM7] {
            let mut console = quiet();
            put(&mut console, PROGRAM, &[opcode, FOREVER, 0, 0, 0, 0, 0, 0]);
            console.cores[side].cpu.r[1] = offset;
            if side == ARM9 {
                go::<ARM9>(&mut console, PROGRAM, 100);
            } else {
                go::<ARM7>(&mut console, PROGRAM, 100);
            }
            let seen = word(&mut console, PROGRAM + target);
            assert_eq!(seen, (PROGRAM + 12) & mask, "{opcode:X}, side {side}");
        }
    }
}

/// A word that moves memory ends the instruction's page. What it stores after that must not
/// change where the program goes on.
#[test]
fn stores_of_several_words_to_the_bank_registers_go_on_behind_them() {
    const BANKS: u32 = 0x0400_0240;
    // The program counts in r5 what comes behind the store.
    let arm = |store| [store, 0xE285_5001, FOREVER];
    let programs = [
        ("strd r2, [r0]", BANKS, false, arm(0xE1C0_20F0)),
        ("strd r2, [r0, #-4]", BANKS + 4, false, arm(0xE140_20F4)),
        ("strd r2, [r0], #8", BANKS, false, arm(0xE0C0_20F8)),
        ("strd r2, [r0, #8]!", BANKS - 8, false, arm(0xE1E0_20F8)),
        ("strd r2, [r0, r4]", BANKS, false, arm(0xE180_20F4)),
        (
            "strdal r2, [r0], only the second",
            BANKS - 4,
            false,
            arm(0xE1C0_20F0),
        ),
        ("stmia r0, {r2, r3}", BANKS, false, arm(0xE880_000C)),
        ("stmdb r0!, {r2, r3}", BANKS + 8, false, arm(0xE920_000C)),
        ("swp r6, r2, [r0]", BANKS, false, arm(0xE100_6092)),
        // stmia r0!, {r2, r3}; adds r5, #1; b .
        ("Thumb stmia", BANKS, true, [0x3501_C00C, 0xE7FE, 0]),
        // push {r2, r3}; adds r5, #1; b .
        ("Thumb push", BANKS + 8, true, [0x3501_B40C, 0xE7FE, 0]),
    ];
    for (name, base, thumb, program) in programs {
        for conditional in [false, true] {
            if thumb && conditional {
                continue;
            }
            let mut console = quiet();
            let mut program = program;
            if conditional {
                // The condition "not equal", which holds.
                program[0] = program[0] & 0x0FFF_FFFF | 0x1000_0000;
            }
            put(&mut console, PROGRAM, &program);
            let cpu = &mut console.cores[ARM9].cpu;
            cpu.thumb = thumb;
            cpu.r[..6].copy_from_slice(&[base, 0, 0x8080_8081, 0x0380_8080, 0, 0]);
            cpu.r[13] = base;
            run_on(&mut console, PROGRAM, 400);
            let end = PROGRAM + if thumb { 4 } else { 8 };
            let core = &console.cores[ARM9];
            assert_eq!((core.cpu.r[5], core.pc), (1, end), "{name}, {conditional}");
        }
    }
}

/// The first word of a STRD starts a transfer that moves memory.
#[test]
fn a_transfer_to_the_bank_registers_in_mid_instruction() {
    let mut console = quiet();
    put(&mut console, 0x0220_0000, &[0x8080_8081]);
    // strd r2, [r0], #8; add r5, r5, #1; b .: the control of channel 0, the source of 1.
    put(&mut console, PROGRAM, &[0xE0C0_20F8, 0xE285_5001, FOREVER]);
    for (offset, value) in [(0xB0, 0x0220_0000), (0xB4, 0x0400_0240)] {
        console.write_io(ARM9, 0x0400_0000 + offset, value, !0, 0);
    }
    let registers = &mut console.cores[ARM9].cpu.r;
    registers[..6].copy_from_slice(&[0x0400_00B8, 0, 0x8400_0001, 0x0220_0000, 0, 0]);
    run_on(&mut console, PROGRAM, 400);
    assert_eq!(console.vram.control[0], 0x81);
    let core = &console.cores[ARM9];
    assert_eq!((core.cpu.r[5], core.pc), (1, PROGRAM + 8));
}

/// The computer's time is not in a state, not even while the chip tells it. After loading it
/// goes on telling.
#[test]
fn a_state_made_while_the_clock_chip_answers() {
    let ask = |host| {
        let mut console = quiet();
        console.rtc.set_host_time(Some(host));
        console.rtc.write(0x72, 0);
        console.rtc.write(0x76, 0);
        for bit in 0..8 {
            // Year, month, day and so on.
            let data = 0xA6 >> (7 - bit) & 1;
            console.rtc.write(0x74 | data, 0);
            console.rtc.write(0x76 | data, 0);
        }
        console
    };
    let byte = |console: &mut Console| {
        (0..8).fold(0, |byte, bit| {
            console.rtc.write(0x64, 0);
            console.rtc.write(0x66, 0);
            byte | (console.rtc.read() & 1) << bit
        })
    };
    let [mut first, mut second] = [1_700_000_000, 1_800_000_000].map(ask);
    assert!(state(&mut first) == state(&mut second));
    let years = [&mut first, &mut second].map(|console| {
        let mut copy = reloaded(console);
        copy.rtc.set_host_time(Some(1_700_000_000));
        [byte(&mut copy), byte(console)]
    });
    // November 2023 and January 2027.
    assert_eq!(years, [[0x23, 0x23], [0x23, 0x27]]);
}

/// Whatever moves: the tables are those that a console has that begins with them.
#[test]
fn moved_tightly_coupled_memory_uncovers_what_was_there() {
    let mut console = quiet();
    let mut random = Random(77);
    console.write_io(ARM9, 0x0400_0240, 0x8080_8081, !0, 0);
    let bases = [
        0x027E_0000,
        0x0300_0000,
        0x0500_0000,
        0x0600_0000,
        0x0B00_0000,
        0xFFFF_0000,
        0,
    ];
    for _ in 0..200 {
        let base = bases[random.next() as usize % bases.len()] + ((random.next() % 9) << 12);
        let size = 3 + random.next() % 14;
        console.cores[ARM9].cpu.r[0] = base | size << 1;
        console.coprocessor(0xEE09_0F11);
        let mut copy = reloaded(&mut console);
        for page in (0..0x0C00).chain(0xFFF0..0x1_0000u32) {
            let address = page << 16 | (random.next() % 16) << 12;
            let of = |console: &mut Console| {
                (
                    console.memory.place(ARM9, address),
                    console.memory.write_place::<1>(ARM9, address),
                    console.memory.write_place::<4>(ARM9, address),
                )
            };
            assert_eq!(
                of(&mut console),
                of(&mut copy),
                "{address:X}, DTCM at {base:X}"
            );
        }
    }
}

#[test]
fn code_in_overlapping_banks_is_decoded_anew() {
    let mut console = quiet();
    // Banks A and B both at the beginning of the background memory.
    console.write_io(ARM9, 0x0400_0240, 0x8181, 0xFFFF, 0);
    let at = 0x0600_0000;
    // add r5, r5, #1; bx lr
    put(&mut console, at, &[0xE285_5001, 0xE12F_FF1E]);
    put(&mut console, PROGRAM, &[FOREVER]);
    let added = |console: &mut Console| {
        console.cores[ARM9].cpu.r[5] = 0;
        console.cores[ARM9].cpu.r[14] = PROGRAM;
        go::<ARM9>(console, at, 100);
        console.cores[ARM9].cpu.r[5]
    };
    assert_eq!(added(&mut console), 1);
    // add r5, r5, #0x100, through a mirror
    put(&mut console, at + 0x8_0000, &[0xE285_5C01]);
    assert_eq!(added(&mut console), 0x100);
}

/// One of the banks gets other code while it is plain memory.
#[test]
fn code_in_overlapping_banks_may_change_elsewhere() {
    const BANK_A: u32 = 0x0680_0000;
    const BANK_B: u32 = 0x0682_0000;
    let mut console = quiet();
    let map = |console: &mut Console, value| {
        console.write_io(ARM9, 0x0400_0240, value, 0xFFFF, 0);
    };
    map(&mut console, 0x8080);
    // add r5, r5, #1; bx lr
    put(&mut console, BANK_A, &[0xE285_5001, 0xE12F_FF1E]);
    put(&mut console, BANK_B, &[0, 0]);
    put(&mut console, PROGRAM, &[FOREVER]);
    let added = |console: &mut Console| {
        console.cores[ARM9].cpu.r[5] = 0;
        console.cores[ARM9].cpu.r[14] = PROGRAM;
        go::<ARM9>(console, 0x0600_0000, 100);
        console.cores[ARM9].cpu.r[5]
    };
    map(&mut console, 0x8181);
    assert_eq!(added(&mut console), 1);
    map(&mut console, 0x8080);
    // add r5, r5, #0x100
    put(&mut console, BANK_A, &[0xE285_5C01]);
    map(&mut console, 0x8181);
    assert_eq!(added(&mut console), 0x100);
}

/// The frontend asks for the places once, and reads there from then on.
#[test]
fn the_memory_map_stays_where_it_is() {
    fn blocks(console: &mut Console) -> Vec<(u32, usize, *const u8)> {
        let mut blocks = Vec::new();
        console.memory_map(&mut |start, block| blocks.push((start, block.len(), block.as_ptr())));
        blocks
    }
    let mut console = quiet();
    let before = blocks(&mut console);
    let sizes: Vec<_> = before.iter().map(|block| (block.0, block.1)).collect();
    assert_eq!(sizes, [(0x0200_0000, 4 << 20), (0x0E00_0000, 16 << 10)]);
    place_dtcm(&mut console, DTCM_AT);
    put(&mut console, DTCM_AT + 4, &[0x1234_5678]);
    put(&mut console, 0x0200_0004, &[0x8765_4321]);
    let mut words = Vec::new();
    console.memory_map(&mut |_, block| words.push(block[4..8].to_vec()));
    assert_eq!(words[0], 0x8765_4321_u32.to_le_bytes());
    assert_eq!(words[1], 0x1234_5678_u32.to_le_bytes());
    let saved = state(&mut console);
    console.reset();
    assert_eq!(blocks(&mut console), before);
    assert!(console.load_state(&saved));
    assert_eq!(blocks(&mut console), before);
}

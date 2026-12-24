//! Loops that look as if they only waited.

use nostyra_core_kit::SavedState;

use crate::test_programs::{both_ways, console, set, state, word, STOP};

/// The registers are the same at each end of the inner loop, which goes round once.
#[test]
fn a_loop_around_a_loop_keeps_its_effects() {
    let arm = [
        0xE3A0_1402, // MOV R1,#0x2000000
        0xE591_0000, // outer: LDR R0,[R1]
        0xE280_0001, // ADD R0,R0,#1
        0xE581_0000, // STR R0,[R1]
        0xE3A0_0000, // MOV R0,#0
        0xE3A0_4002, // MOV R4,#2
        0xE254_4001, // inner: SUBS R4,R4,#1
        0x1AFF_FFFD, // BNE inner
        0xEAFF_FFF7, // B outer
    ];
    // The inner loop ends in the middle.
    let thumb = [
        0xE3A0_1402, // MOV R1,#0x2000000
        0xE28F_0001, // ADD R0,PC,#1
        0xE12F_FF10, // BX R0
        0x3001_6808, // outer: LDR R0,[R1]; ADD R0,#1
        0x2000_6008, // STR R0,[R1]; MOV R0,#0
        0x2400_4280, // CMP R0,R0; MOV R4,#0
        0x406C_2501, // MOV R5,#1; inner: EOR R4,R5
        0xE7FC_D000, // BEQ behind the loop; B inner
        0x46C0_E7F4, // B outer
    ];
    for code in [&arm[..], &thumb] {
        let [fast, plain] = both_ways(code, 4).map(|mut m| word(&mut m, 0));
        assert!(plain > 1000);
        assert_eq!(fast, plain);
    }
}

#[test]
fn a_loop_that_polls_the_sound_status_ends_in_time() {
    let code = [
        &[0xE3A0_1404, 0xE3A0_2402][..], // MOV R1,#0x4000000; MOV R2,#0x2000000
        &set(0, 0x0081_0000),
        &[0xE581_0100], // timer 0 counts every 64 clocks
        &set(0, 0x80),
        &[0xE1C1_08B4], // sound on
        &set(0, 0xF03F),
        &[0xE1C1_06B2], // length 1, volume 15
        &set(0, 0xC400),
        &[0xE1C1_06B4],                           // start with length
        &[0xE1D1_08B4, 0xE310_0001, 0x1AFF_FFFC], // LDRH R0,[R1,#0x84]; TST R0,#1; BNE
        &[0xE591_0100, 0xE582_0000, STOP],
    ]
    .concat();
    let [fast, plain] = both_ways(&code, 4).map(|mut console| word(&mut console, 0));
    assert_eq!(fast, plain, "the timer when the loop ended");
}

#[test]
fn a_waiting_loop_that_gets_a_store_is_no_waiting_loop() {
    let [fast, plain] = [false, true].map(|plain| {
        let mut console = console(b"", &[STOP]);
        console.waiting.no_shortcuts = plain;
        let clock = console.time.clock;
        let code = [
            0xE591_0000, // LDR R0,[R1]
            0xE280_0001, // ADD R0,R0,#1
            0xE1A0_0000, // NOP, later STR R0,[R1]
            0xE3A0_0000, // MOV R0,#0
            0xE150_0000, // CMP R0,R0
            0x0AFF_FFF9, // BEQ to the start
        ];
        for (address, opcode) in (0x0300_0000..).step_by(4).zip(code) {
            console.write32(address, opcode, clock);
        }
        console.cpu.r[1] = 0x0200_0000;
        console.enter(0x0300_0000);
        console.run_frame(0, false);
        let clock = console.time.clock;
        console.write32(0x0300_0008, 0xE581_0000, clock);
        console.run_frame(0, false);
        word(&mut console, 0)
    });
    assert_eq!(fast, plain);
}

/// Loading a state forgets which RAM holds code. What was known about a loop there has to go
/// with it: this one is left before its first half is decoded again, so nobody notices that
/// a store is written into that half.
#[test]
fn a_waiting_loop_may_get_a_store_after_a_state_is_loaded() {
    let [fast, plain] = [false, true].map(|plain| {
        let mut console = console(b"", &[STOP]);
        console.waiting.no_shortcuts = plain;
        let clock = console.time.clock;
        let code = [
            0xE591_0000, // LDR R0,[R1]
            0xE280_0001, // ADD R0,R0,#1
            0xE1A0_0000, // NOP, later STR R0,[R1]
            0xE3A0_0000, // MOV R0,#0
            0xE150_0000, // CMP R0,R0
            0x0AFF_FFF9, // BEQ to the start
            0xE12F_FF12, // BX R2, to the cartridge
        ];
        for (address, opcode) in (0x0300_0000..).step_by(4).zip(code) {
            console.write32(address, opcode, clock);
        }
        (console.cpu.r[1], console.cpu.r[2]) = (0x0200_0000, 0x0800_00C0);
        console.enter(0x0300_0000);
        console.run_frame(0, false);
        let saved = state(&mut console);
        assert!(console.load_state(&saved));
        // The end of the loop, and out.
        console.cpu.z = 1;
        console.enter(0x0300_0014);
        console.run_frame(0, false);
        let clock = console.time.clock;
        console.write32(0x0300_0008, 0xE581_0000, clock);
        console.enter(0x0300_0000);
        console.run_frame(0, false);
        word(&mut console, 0)
    });
    assert!(plain > 1000);
    assert_eq!(fast, plain);
}

/// A part of the loop that never ran is code, too.
#[test]
fn a_waiting_loop_may_get_a_store_where_it_never_was() {
    let [fast, plain] = [false, true].map(|plain| {
        let mut console = console(b"", &[STOP]);
        console.waiting.no_shortcuts = plain;
        let clock = console.time.clock;
        let nop = 0x46C0;
        let code = [
            0x6808, // LDR R0,[R1]
            0x2A00, // CMP R2,#0
            0xD00E, // BEQ to MOV
            nop, nop, nop, nop, nop, nop,    //
            0x3001, // ADD R0,#1
            nop,    // later STR R0,[R1]
            nop, nop, nop, nop, nop, nop, nop,    //
            0x2000, // MOV R0,#0
            0x4280, // CMP R0,R0
            0xD0EA, // BEQ to the start
        ];
        for (address, opcode) in (0x0300_0000..).step_by(2).zip(code) {
            console.write16(address, opcode, clock);
        }
        (console.cpu.r[1], console.cpu.r[2]) = (0x0200_0000, 0);
        console.set_thumb(true);
        console.enter(0x0300_0000);
        console.run_frame(0, false);
        let clock = console.time.clock;
        console.write16(0x0300_0014, 0x6008, clock);
        console.cpu.r[2] = 1;
        console.run_frame(0, false);
        word(&mut console, 0)
    });
    assert!(plain > 1000);
    assert_eq!(fast, plain);
}

/// Loops across two pages of decoded code are skipped, too, and nothing else changes.
#[test]
fn a_loop_may_lie_across_pages() {
    // LDRH R0,[R1,#6]; CMP R0,#n; BNE, at every distance from the end of the page.
    for place in 0xCC..0xD2 {
        let mut code = vec![0xE1A0_0000; place];
        code[0] = 0xE3A0_1404;
        code.extend([0xE1D1_00B6, 0xE350_0014, 0x1AFF_FFFC]);
        code.extend([0xE282_2001, STOP]); // ADD R2,R2,#1
        let [fast, plain] = both_ways(&code, 2);
        assert_eq!([fast.cpu.r[2], plain.cpu.r[2]], [1, 1]);
        assert!(fast.time == plain.time && fast.pc() == plain.pc());
    }
}

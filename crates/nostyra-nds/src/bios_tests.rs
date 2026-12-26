//! Our BIOS, called by small programs as games do.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use crate::console::{Console, ARM9};
use crate::interrupts::line;
use crate::memory::DTCM;
use crate::state_tests::{run, LOAD_ROM};

/// Free main memory: the program, then what it works with.
const PROGRAM: u32 = 0x0230_0000;
const HANDLER: u32 = PROGRAM + 0x100;
const GETTERS: u32 = PROGRAM + 0x200;
const SOURCE: u32 = PROGRAM + 0x1000;
const TARGET: u32 = PROGRAM + 0x2000;

fn put(console: &mut Console, address: u32, words: &[u32]) {
    for (address, word) in (address..).step_by(4).zip(words) {
        console.store_any::<ARM9, 4>(address, word.to_le_bytes(), 0);
    }
}

fn get<const N: usize>(console: &mut Console, address: u32) -> [u8; N] {
    std::array::from_fn(|i| {
        let [byte] = console.load_any::<ARM9, 1>(address + i as u32, 0).0;
        byte
    })
}

/// Lets the ARM9 go on with this program.
fn start(console: &mut Console, program: &[u32]) {
    put(console, PROGRAM, program);
    let core = &mut console.cores[ARM9];
    core.pc = PROGRAM;
    core.cpu.thumb = false;
    core.code.clear();
    core.interrupts.master = false;
    core.halted = false;
    core.waits = false;
}

/// Calls a function to unpack `source`, and gives the first bytes of the target.
fn unpack(number: u32, source: &[u8]) -> [u8; 8] {
    let mut console = Console::start(LOAD_ROM).unwrap();
    run(&mut console, 2, false);
    for (address, &byte) in (SOURCE..).zip(source) {
        console.store_any::<ARM9, 1>(address, [byte], 0);
    }
    // One that gives a word, which serves to open the source too, one for a halfword, and
    // one for a byte. None closes it.
    let getters = [
        0xE590_0000,
        0xE12F_FF1E,
        0xE1D0_00B0,
        0xE12F_FF1E,
        0xE5D0_0000,
        0xE12F_FF1E,
    ];
    put(&mut console, GETTERS, &getters);
    let table = [GETTERS, 0, GETTERS + 16, GETTERS + 8, GETTERS];
    put(&mut console, GETTERS + 0x40, &table);
    start(&mut console, &[0xEF00_0000 | number << 16, 0xEAFF_FFFE]);
    console.cores[ARM9].cpu.r[..4].copy_from_slice(&[SOURCE, TARGET, 0, GETTERS + 0x40]);
    run(&mut console, 2, false);
    assert_eq!(console.cores[ARM9].pc, PROGRAM + 4, "it comes back");
    get(&mut console, TARGET)
}

#[test]
fn repeated_text_is_unpacked() {
    // Three letters, then six more from three places before.
    let packed = [0x10, 9, 0, 0, 0x10, b'a', b'b', b'c', 0x30, 0x02, 0, 0];
    for number in [0x11, 0x12] {
        assert_eq!(&unpack(number, &packed), b"abcabcab", "SWI {number:X}h");
    }
}

#[test]
fn runs_are_unpacked() {
    // Five times the same, then four as they are.
    let packed = [0x30, 9, 0, 0, 0x82, b'x', 0x03, b'a', b'b', b'c', b'd', 0];
    for number in [0x14, 0x15] {
        assert_eq!(&unpack(number, &packed), b"xxxxxabc", "SWI {number:X}h");
    }
}

#[test]
fn codes_of_different_length_are_unpacked() {
    // 0 is A, 10 is B, 11 is C: the root and the node behind it, then the bits of ABCABCAB.
    let bits: u32 = 0b0101_1010_1101_0000 << 16;
    let mut packed = vec![0x28, 8, 0, 0, 3, 0x80, b'A', 0xC0, b'B', b'C', 0, 0];
    packed.extend(bits.to_le_bytes());
    assert_eq!(&unpack(0x13, &packed), b"ABCABCAB");
}

#[test]
fn waiting_for_the_picture_ends_once_per_picture() {
    let mut console = Console::start(LOAD_ROM).unwrap();
    run(&mut console, 2, false);
    // Acknowledges the interrupt and notes it.
    put(
        &mut console,
        HANDLER,
        &[0xE3A0_2001, 0xE584_2000, 0xE585_2000, 0xE12F_FF1E],
    );
    // Counts how often the function returns.
    start(&mut console, &[0xEF05_0000, 0xE287_7001, 0xEAFF_FFFC]);
    console.memory.set(DTCM + 0x3FFC, HANDLER.to_le_bytes());
    let base = console.cores[ARM9].cpu.r[13] & !0x3FFF;
    let core = &mut console.cores[ARM9];
    core.cpu.r[4..8].copy_from_slice(&[0x0400_0214, base + 0x3FF8, 0, 0]);
    core.cpu.irq_off = false;
    core.interrupts.enabled = line::VBLANK;
    core.interrupts.master = true;
    console.write_io(ARM9, 0x0400_0004, 8, 0xFFFF, 0);
    run(&mut console, 10, false);
    let count = console.cores[ARM9].cpu.r[7];
    assert!((9..=11).contains(&count), "{count} times");
}

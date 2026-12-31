//! What a program may do that games do seldom.

use nostyra_core_kit::SavedState;

use crate::console::{Console, NEVER};
use crate::cpu::cop0;
use crate::state_tests::{state, SMALL};

const NOP: u32 = 0;
const BRANCH_TO_ITSELF: u32 = 0x1000_FFFF;
const COUNT: u32 = 0x2508_0001; // ADDIU r8, r8, 1

/// A machine with nothing but this program in it, at 0x80002000.
fn with_program(words: &[u32]) -> Console {
    let mut console = Console::new(SMALL).unwrap();
    console.times = [NEVER; 8];
    console.cpu.cop0[cop0::STATUS] = 0x3400_0000;
    for (at, word) in (0x2000..).step_by(4).zip(words) {
        console.ram.write32(at, *word);
    }
    console.cpu.pc = 0x8000_2000;
    console
}

fn run(console: &mut Console, cycles: u64) {
    let end = console.clock + cycles;
    while console.clock < end {
        console.next_event = end;
        console.run_cpu();
    }
}

/// Another thread of the game may come the same way to the loop that waits. The first time,
/// the loop is not decoded yet.
#[test]
fn an_endless_loop_can_be_reached_again() {
    let jump = 0x0800_0000 | (0x2008 >> 2);
    for endless in [BRANCH_TO_ITSELF, jump] {
        let play = |through_a_state: bool| {
            let mut console = with_program(&[COUNT, COUNT, endless, NOP]);
            for round in 1..=4 {
                console.cpu.pc = 0x8000_2000;
                run(&mut console, 10_000);
                assert_eq!((console.cpu.r[8], console.cpu.pc), (round * 2, 0x8000_2008));
                if through_a_state {
                    let state = state(&mut console);
                    assert!(console.load_state(&state));
                }
            }
            console.clock
        };
        assert_eq!(play(false), play(true));
    }
}

/// Decoding the way to a loop must not make it another loop, as a loaded state would not know.
#[test]
fn an_endless_loop_stays_one() {
    // The loop is the first thing of its piece of 64 bytes, the way to it is before.
    let mut words = [NOP; 18];
    words[15] = COUNT;
    words[16] = BRANCH_TO_ITSELF;
    let play = |through_a_state: bool| {
        let mut console = with_program(&words);
        for pc in [0x8000_2040, 0x8000_203C] {
            console.cpu.pc = pc;
            run(&mut console, 10_000);
        }
        if through_a_state {
            let state = state(&mut console);
            assert!(console.load_state(&state));
        }
        console.cpu.pc = 0x8000_2040;
        [997, 998, 999, 1000].map(|cycles| {
            run(&mut console, cycles);
            console.clock
        })
    };
    assert_eq!(play(false), play(true));
}

/// Uncached code waits for memory once per instruction that runs, not for those behind it.
#[test]
fn code_that_is_not_cached_takes_its_time() {
    let mut console = with_program(&[COUNT, 0x1000_FFFE, NOP]);
    console.cpu.pc = 0xA000_2000;
    run(&mut console, 1_000_000);
    let turn = 1_000_000 / console.cpu.r[8];
    assert!(
        (60..150).contains(&turn),
        "{turn} cycles for three instructions"
    );
}

/// A jump to its own place in RAM, but seen through the TLB: that leads elsewhere.
#[test]
fn a_jump_on_a_mapped_page_goes_where_it_says() {
    // At 0x00402000: J 0x2000. At 0x00002000, which is another page: COUNT and the loop.
    let mut console = with_program(&[0x0800_0800, NOP]);
    for (at, word) in (0x5000..).step_by(4).zip([COUNT, BRANCH_TO_ITSELF, NOP]) {
        console.ram.write32(at, word);
    }
    for (index, page, frame) in [(0, 0x0040_2000, 2), (1, 0x0000_2000, 5)] {
        for (register, value) in [
            (cop0::INDEX, index),
            (cop0::ENTRY_HI, page),
            (cop0::ENTRY_LO0, frame << 6 | 7),
            (cop0::ENTRY_LO1, 1),
        ] {
            console.write_cop0(register as u8, value, 0);
        }
        console.cop0_operation(2, 0);
    }
    console.cpu.pc = 0x0040_2000;
    run(&mut console, 10_000);
    assert_eq!((console.cpu.r[8], console.cpu.pc), (1, 0x2004));
}

/// The handler of a TLB miss takes the page as the machine noted it, with the sign in the
/// upper bits. TLBP has to know it again, whoever writes ENTRY_HI.
#[test]
fn a_page_in_the_upper_segments_is_found_again() {
    let mut console = with_program(&[]);
    console.note_bad_address(0xC000_2000, 2 | 1 << 31);
    console.cpu.cop0[cop0::ENTRY_LO0] = 0x1F;
    console.cpu.cop0[cop0::ENTRY_LO1] = 0x1F;
    console.cpu.cop0[cop0::INDEX] = 3;
    console.cop0_operation(2, 0);
    let page = 0xC000_2000u32 as i32 as u64;
    console.write_cop0(cop0::ENTRY_HI as u8, page, 0);
    console.cop0_operation(8, 0);
    assert_eq!(console.cpu.cop0[cop0::INDEX], 3);
}

/// The parts of a word that are loaded and stored one by one name their own address.
#[test]
fn a_failed_part_names_its_address() {
    // LWL, LWR, LDL, LDR, SWL, SWR, SDL and SDR of r9, 5(r8), where nothing is mapped.
    for code in [0x22, 0x26, 0x1A, 0x1B, 0x2A, 0x2E, 0x2C, 0x2D] {
        let mut console = with_program(&[code << 26 | 8 << 21 | 9 << 16 | 5]);
        console.cpu.r[8] = 0x0010_0000;
        console.next_event = console.clock + 1;
        console.run_cpu();
        assert_eq!(console.cpu.cop0[cop0::BAD_ADDRESS], 0x0010_0005, "{code:x}");
    }
}

/// Pages are remembered where the lowest bits of their numbers say: others with the same bits,
/// and what the TLB said before, must not be taken for them.
#[test]
fn remembered_pages_follow_the_tlb() {
    let mut console = with_program(&[]);
    for frame in 1..=8 {
        console.ram.write32(frame << 12, frame * 0x11);
    }
    let map = |console: &mut Console, index: u64, page: u64, frames: [u64; 2]| {
        for (register, value) in [
            (cop0::INDEX, index),
            (cop0::ENTRY_HI, page),
            (cop0::ENTRY_LO0, frames[0] << 6 | 7),
            (cop0::ENTRY_LO1, frames[1] << 6 | 3),
        ] {
            console.write_cop0(register as u8, value, 0);
        }
        console.cop0_operation(2, 0);
    };
    let load = |console: &mut Console, address: u32| {
        let place = console.cpu.translate(address, false).unwrap();
        console.ram.read32(place)
    };
    // 32 pages apart.
    let (first, second) = (0x0040_0000, 0x0042_0000);
    map(&mut console, 0, first, [1, 2]);
    map(&mut console, 1, second, [3, 4]);
    for _ in 0..2 {
        for (page, frame) in [(first, 1), (second, 3)] {
            assert_eq!(load(&mut console, page as u32), frame * 0x11);
            assert_eq!(load(&mut console, page as u32 + 0x1000), (frame + 1) * 0x11);
            // The second one of each pair cannot be written, though it has just been read.
            assert!(console.cpu.translate(page as u32, true).is_ok());
            assert!(console.cpu.translate(page as u32 + 0x1000, true).is_err());
        }
    }
    map(&mut console, 0, first, [5, 6]);
    assert_eq!(load(&mut console, first as u32), 0x55);
    assert_eq!(load(&mut console, first as u32 + 0x1000), 0x66);
}

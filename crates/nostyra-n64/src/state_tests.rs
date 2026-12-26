//! States with our own test programs: the small one, and the one that keeps all units busy.

use nostyra_core_kit::{Input, Machine, Memory, Outputs, SavedState};

use crate::console::{interrupt, Console, Event};

pub const SMALL: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test.z64");
pub const LOAD: &[u8] = include_bytes!("../../../test-assets/roms/nostyra-test-n64-load.z64");

pub fn run(console: &mut Console, frames: u32, video: bool, audio: bool) {
    for _ in 0..frames {
        console.run_frame(&Input::NONE, Outputs { video, audio });
        console.audio().clear();
    }
}

pub fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    console.save_state(&mut state);
    state
}

#[test]
fn a_state_goes_on_where_it_was_made() {
    for rom in [SMALL, LOAD] {
        let mut console = Console::new(rom).unwrap();
        run(&mut console, 25, true, true);
        let early = state(&mut console);
        run(&mut console, 20, true, true);
        let late = state(&mut console);
        assert!(early != late, "the program does nothing");
        // In a machine that knows nothing of it, and in the one that is further already.
        for mut other in [Console::new(rom).unwrap(), console] {
            assert!(other.load_state(&early));
            assert!(state(&mut other) == early);
            run(&mut other, 20, true, true);
            assert!(state(&mut other) == late);
        }
    }
}

#[test]
fn what_is_not_shown_or_heard_happens_all_the_same() {
    let run_with = |video, audio| {
        let mut console = Console::new(LOAD).unwrap();
        run(&mut console, 45, video, audio);
        state(&mut console)
    };
    let all = run_with(true, true);
    assert!(run_with(false, true) == all, "without pictures");
    assert!(run_with(true, false) == all, "without sound");
    assert!(run_with(false, false) == all, "without both");
}

/// The programs count their pictures at this place.
#[test]
fn the_load_program_reaches_its_thirty_pictures_per_second() {
    let mut console = Console::new(LOAD).unwrap();
    run(&mut console, 60, false, false);
    let before = console.ram.read32(0xF_0000);
    run(&mut console, 60, false, false);
    assert_eq!(console.ram.read32(0xF_0000) - before, 30);
}

/// Conker's Bad Fur Day stands still if it hears of these two the other way round.
#[test]
fn the_rsp_is_done_before_the_picture_it_ordered() {
    let mut console = Console::new(SMALL).unwrap();
    let list = 0x10_0000;
    console.ram.write32(list, 0xE900_0000); // SYNC_FULL
    console.ram.write32(list + 4, 0);
    let program = [
        0x3C08_0010, // LUI r8, 0x10
        0x4088_4000, // MTC0 r8, DPC_START
        0x2508_0008, // ADDIU r8, r8, 8
        0x4088_4800, // MTC0 r8, DPC_END
        0x0000_0000,
        0x0000_0000,
        0x0000_000D, // BREAK
    ];
    for (at, word) in (0x1000..).step_by(4).zip(program) {
        console.rsp.write_memory(at, word);
    }
    let start = console.clock;
    console.write_sp(4, 0x101, start); // run, and an interrupt at the end
    let mut now = start;
    while console.read_dpc(1, now) != list + 8 {
        now += 1;
        console.run_rsp(now);
    }
    assert_eq!(console.mi_interrupts, 0);
    console.clock = now + 100;
    console.handle_events();
    assert_eq!(console.mi_interrupts, interrupt::SP | interrupt::DP);
}

/// The times lie together at the end of a state.
#[test]
fn impossible_times_do_not_stop_the_machine() {
    let mut console = Console::new(LOAD).unwrap();
    run(&mut console, 30, false, false);
    let whole = state(&mut console);
    let first = whole.len() - 80;
    assert_eq!(whole[first..first + 8], console.clock.to_le_bytes());
    for at in (first..whole.len()).step_by(8) {
        for value in [0, 1 << 40, u64::MAX / 2, u64::MAX] {
            let mut damaged = whole.clone();
            damaged[at..at + 8].copy_from_slice(&value.to_le_bytes());
            assert!(console.load_state(&damaged));
            let start = console.clock;
            run(&mut console, 2, true, true);
            assert!(console.clock - start < crate::console::CPU_CLOCK / 10);
        }
    }
}

/// Lists and copies that would take minutes on a real console take no longer here than there.
#[test]
fn garbage_for_the_rcp_takes_its_time() {
    let mut console = Console::new(SMALL).unwrap();
    // A picture of 1024 pixels, and rectangles that fill it, all over RAM.
    for at in (0x10_0000..0x70_0000).step_by(16) {
        console.ram.write32(at, 0xF6FF_FFFF);
        console.ram.write32(at + 8, 0xF6FF_FFFF);
    }
    for (n, word) in [0xFF10_03FF, 0x70_0000, 0xED00_0000, 0x00FF_FFFF]
        .into_iter()
        .enumerate()
    {
        console.ram.write32(0x10_0000 + n as u32 * 4, word);
    }
    console.write_dpc(0, 0x10_0000, 0);
    console.write_dpc(1, 0x70_0000, 0);
    let first = console.read_dpc(2, 0);
    assert!(first < 0x20_0000, "{first:X}");
    run(&mut console, 5, false, false);
    let second = console.read_dpc(2, 0);
    assert!(first < second && second < 0x20_0000, "{second:X}");

    let mut waits = 0;
    for _ in 0..100 {
        console.write_sp(2, 0x000F_FFF8, 0);
        waits += u64::from(console.copies_behind(0) > 0);
    }
    assert!((50..100).contains(&waits), "{waits}");
}

/// Random bytes in what is not RAM, and in some places of RAM. The game may do anything, but
/// every picture has to end.
#[test]
fn a_damaged_state_does_not_stop_the_machine() {
    let mut console = Console::new(LOAD).unwrap();
    run(&mut console, 30, false, false);
    let whole = state(&mut console);
    let rest = 0x80_0000 + 0x10_0000;
    let mut chance = 1u64;
    let mut below = |end: usize| {
        chance = chance.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(11);
        (chance >> 33) as usize % end
    };
    for _ in 0..40 {
        let mut damaged = whole.clone();
        for _ in 0..below(300) {
            // The first bytes say what kind of file it is, and which game.
            let head = 16 + crate::cartridge::IDENTITY;
            let at = if below(3) == 0 {
                head + below(rest)
            } else {
                head + rest + below(whole.len() - rest - head)
            };
            let length = (1 << below(4)).min(whole.len() - at);
            let byte = [0, 0xFF, below(256) as u8][below(3)];
            damaged[at..at + length].fill(byte);
        }
        assert!(console.load_state(&damaged));
        run(&mut console, 3, true, true);
        let mut copy = Console::new(LOAD).unwrap();
        let now = state(&mut console);
        assert!(copy.load_state(&now));
        assert!(state(&mut copy) == now, "mended states stay as they are");
    }
}

/// A list without an end that says again and again that it is done.
#[test]
fn endless_lists_are_drawn_bit_by_bit() {
    let mut console = Console::new(SMALL).unwrap();
    let list = 0x10_0000;
    // A picture of 1024 by 256 pixels, filled completely.
    let commands = [
        0xFF10_03FF_0020_0000u64,
        0xED00_0000_00FF_C400,
        0xEF30_0000_0000_0000,
        0xF6FF_C3FC_0000_0000,
        0xE900_0000_0000_0000,
    ];
    for (at, command) in (list..)
        .step_by(8)
        .zip(commands.iter().cycle().take(50_000))
    {
        console.ram.write32(at, (command >> 32) as u32);
        console.ram.write32(at + 4, *command as u32);
    }
    console.write_dpc(0, list, 0);
    console.write_dpc(1, list + 50_000 * 8, 0);
    let drawn = (console.read_dpc(2, 0) - list) / 8 / 5;
    // One takes 65,536 cycles. There may be a quarter of a second of them.
    assert!((200..300).contains(&drawn), "{drawn} pictures at once");
}

/// Numbers that no machine gets to by itself. The checks for overflow are on in this test
/// when it is built without optimisation.
#[test]
fn numbers_of_a_damaged_state_do_not_overflow() {
    let mut console = Console::new(LOAD).unwrap();
    run(&mut console, 30, false, false);
    console.clock = u64::MAX;
    console.vi.field_start = 0;
    console.si.ram_address = u32::MAX;
    console.rdp.pipeline.constants.convert = [i32::MAX, i32::MIN, i32::MAX, i32::MIN];
    let damaged = state(&mut console);
    assert!(console.load_state(&damaged));
    console.read_vi(4, console.clock);
    console.write_si(1, 0, console.clock);
    console.finish_si();
    let factors = console.rdp.pipeline.constants.convert;
    assert!(factors.iter().all(|k| (-256..256).contains(k)));
}

/// The buffer ends in many seconds, but the machine is told of its end now.
#[test]
fn a_damaged_state_does_not_ask_for_seconds_of_sound() {
    let mut console = Console::new(LOAD).unwrap();
    run(&mut console, 30, true, true);
    console.ai.ends = u64::MAX;
    console.times[Event::Ai as usize] = 0;
    let damaged = state(&mut console);
    assert!(console.load_state(&damaged));
    let outputs = Outputs {
        video: false,
        audio: true,
    };
    console.run_frame(&Input::NONE, outputs);
    assert!(console.audio().len() < 2 * 2000);
}

/// It would replace the save with the one of the other game.
#[test]
fn a_state_of_another_game_or_region_is_refused() {
    let mut european = SMALL.to_vec();
    european[0x3E] = b'P';
    for other in [LOAD, &european] {
        let mut other = Console::new(other).unwrap();
        run(&mut other, 10, false, false);
        let foreign = state(&mut other);
        let mut game = Console::new(SMALL).unwrap();
        run(&mut game, 10, false, false);
        game.memory(Memory::Battery).fill(0x5A);
        let before = state(&mut game);
        assert!(!game.load_state(&foreign));
        assert!(state(&mut game) == before);
    }
}

/// Nor does it matter how the file keeps its bytes, or whether something is added behind.
#[test]
fn the_same_game_in_another_file_has_the_same_states() {
    let play = |file: &[u8]| {
        let mut console = Console::new(file).unwrap();
        run(&mut console, 20, true, true);
        state(&mut console)
    };
    let usual = play(LOAD);
    for order in [1, 3] {
        let swapped: Vec<u8> = (0..LOAD.len()).map(|n| LOAD[n ^ order]).collect();
        assert!(play(&swapped) == usual);
    }
    let mut longer = LOAD.to_vec();
    longer.resize(LOAD.len() * 2, 0xFF);
    assert!(play(&longer) == usual);
}

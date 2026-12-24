//! Functions of the built-in BIOS, called as programs call them.

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use crate::bios::reg;
use crate::card::Card;
use crate::console::Console;
use crate::test_disc;
use crate::test_programs::state;

const LOOP: u32 = 0x8001_0008;
const TEXT: u32 = 0x8003_0000;
const DATA: u32 = 0x8004_0000;

/// A console that has started the made-up disc.
fn started() -> Console {
    let console = test_disc::with_discs(|path| Console::open(path, &|_| None, false));
    let mut console = console.unwrap();
    for _ in 0..3 {
        console.run_frame();
    }
    console
}

/// Keeps the handler for counters, which comes first, from taking the interrupt at the end
/// of a picture for itself.
fn allow_pictures_to_be_seen(console: &mut Console) {
    call(console, 0xC0, 0xA, &[3, 0]);
}

/// Calls a function (0xA0, 0xB0 or 0xC0 and its number) and waits for it.
fn call(console: &mut Console, table: u32, number: u32, args: &[u32]) -> u32 {
    let before = console.cpu.pc;
    // The function returns into an endless loop.
    console.poke32(LOOP + 0x100, 0x1000_FFFF);
    console.poke32(LOOP + 0x104, 0);
    console.code.forget_all();
    for (i, &arg) in args.iter().enumerate() {
        if i < 4 {
            console.cpu.r[reg::A0 + i] = arg;
        } else {
            console.poke32(console.cpu.r[reg::SP] + 4 * i as u32, arg);
        }
    }
    console.cpu.r[9] = number;
    console.cpu.r[reg::RA] = LOOP + 0x100;
    console.cpu.in_slot = false;
    console.cpu.pc = table;
    let end = console.clock + 33_868_800;
    while console.cpu.pc != LOOP + 0x100 {
        console.run_one_block();
        assert!(console.clock < end, "{table:x}({number:x}) does not return");
    }
    let result = console.cpu.r[reg::V0];
    console.cpu.pc = before;
    result
}

fn call_with_name(console: &mut Console, table: u32, number: u32, name: &str, arg: u32) -> u32 {
    console.poke_bytes(TEXT, name.as_bytes());
    console.poke8(TEXT + name.len() as u32, 0);
    call(console, table, number, &[TEXT, arg])
}

#[test]
fn the_disc_starts_and_starts_again() {
    let mut console = started();
    let count = console.peek32(0x8002_0000);
    assert!(count > 1000, "{count}");
    let ram = console.memory.ram.as_ptr();
    let mut fresh = test_disc::with_discs(|path| Console::open(path, &|_| None, false)).unwrap();
    console.reset();
    assert!(state(&mut console) == state(&mut fresh));
    assert_eq!(
        console.memory.ram.as_ptr(),
        ram,
        "the frontend knows its place"
    );
    // Cards stay as they are.
    console.ports[0].card.data[0x5000] = 1;
    console.reset();
    assert_eq!(console.ports[0].card.data[0x5000], 1);
}

#[test]
fn files_on_the_disc_are_read() {
    let mut console = started();
    let file = call_with_name(&mut console, 0xA0, 0, "cdrom:\\SYSTEM.CNF;1", 1);
    assert_eq!(call(&mut console, 0xA0, 2, &[file, DATA, 0x800]), 0x800);
    assert_eq!(console.peek32(DATA).to_le_bytes(), *b"BOOT");
    assert_eq!(call(&mut console, 0xA0, 4, &[file]), file);
    // Closed twice, and not there.
    assert_eq!(call(&mut console, 0xA0, 4, &[file]), u32::MAX);
    let file = call_with_name(&mut console, 0xA0, 0, "cdrom:\\NOTHING.TXT;1", 1);
    assert_eq!(file, u32::MAX);
}

#[test]
fn files_on_cards_are_written_and_read() {
    let mut console = started();
    let name = "bu10:BATEST-1";
    let content: Vec<u8> = (0..0x100_u32).map(|i| (i * 7) as u8).collect();
    allow_pictures_to_be_seen(&mut console);
    call(&mut console, 0xB0, 0x4A, &[1]);
    call(&mut console, 0xB0, 0x4B, &[]);
    let file = call_with_name(&mut console, 0xB0, 0x32, name, 0x0001_0200);
    assert!(file < 16, "{file:x}");
    call(&mut console, 0xB0, 0x36, &[file]);
    let file = call_with_name(&mut console, 0xB0, 0x32, name, 2);
    console.poke_bytes(DATA, &content);
    assert_eq!(call(&mut console, 0xB0, 0x35, &[file, DATA, 0x100]), 0x100);
    // Only whole sectors.
    assert_eq!(call(&mut console, 0xB0, 0x35, &[file, DATA, 5]), u32::MAX);
    call(&mut console, 0xB0, 0x36, &[file]);
    let card = &console.ports[1].card;
    assert_eq!(card.data[0x2000..0x2100], content);
    assert_eq!(card.name(1), b"BATEST-1");
    assert!(console.ports[0].card.data[..] == Card::new().data[..]);

    let found = call_with_name(&mut console, 0xB0, 0x42, "bu10:BA*", DATA + 0x1000);
    assert_eq!(found, DATA + 0x1000);
    assert_eq!(console.peek32(found).to_le_bytes(), *b"BATE");
    assert_eq!(console.peek32(found + 0x18), 0x2000);
    // Slots of a multitap that is not there.
    assert_eq!(call_with_name(&mut console, 0xB0, 0x42, "bu01:*", DATA), 0);
    assert_eq!(call_with_name(&mut console, 0xB0, 0x45, name, 0), 1);
    assert_eq!(call_with_name(&mut console, 0xB0, 0x42, "bu10:*", DATA), 0);
}

#[test]
fn controllers_are_read_in_the_background() {
    let mut console = started();
    allow_pictures_to_be_seen(&mut console);
    call(&mut console, 0xB0, 0x12, &[DATA, 0x22, DATA + 0x40, 0x22]);
    call(&mut console, 0xB0, 0x13, &[]);
    let mut input = Input::NONE;
    // Cross, and two directions at once that exclude each other.
    input.pads[0] = 1 | 1 << 6 | 1 << 7;
    input.pads[1] = 1 << 3;
    for _ in 0..3 {
        let nothing = Outputs {
            video: false,
            audio: false,
        };
        console.step(&input, nothing);
    }
    let bytes = |console: &Console, at| console.peek32(at).to_le_bytes();
    assert_eq!(bytes(&console, DATA), [0, 0x41, 0xFF, 0xBF]);
    assert_eq!(bytes(&console, DATA + 0x40), [0, 0x41, 0xF7, 0xFF]);
}

#[test]
fn a_state_in_the_middle_goes_on_the_same() {
    let mut console = started();
    allow_pictures_to_be_seen(&mut console);
    call(&mut console, 0xB0, 0x12, &[DATA, 0x22, DATA + 0x40, 0x22]);
    call(&mut console, 0xB0, 0x13, &[]);
    let mut other = started();
    for frame in 0..30 {
        let saved = state(&mut console);
        assert!(other.load_state(&saved));
        for console in [&mut console, &mut other] {
            console.run_frame();
        }
        assert!(state(&mut console) == state(&mut other), "frame {frame}");
    }
}

//! Functions of the built-in BIOS, called as programs call them.

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use crate::bios::{place, reg};
use crate::card::{Card, NEW};
use crate::console::Console;
use crate::test_disc;
use crate::test_programs::{for_each_seed, state, Random};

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

/// What a program would do with a function of its own: compares two words.
const COMPARE: [u32; 5] = [
    0x8C82_0000, // lw v0, 0(a0)
    0x8CA3_0000, // lw v1, 0(a1)
    0,
    0x03E0_0008, // jr ra
    0x0043_1023, // subu v0, v0, v1
];

fn with_compare(console: &mut Console, values: &[u32]) -> u32 {
    let compare = 0x8005_0000;
    for (i, opcode) in COMPARE.into_iter().enumerate() {
        console.poke32(compare + 4 * i as u32, opcode);
    }
    for (i, &value) in values.iter().enumerate() {
        console.poke32(DATA + 4 * i as u32, value);
    }
    compare
}

#[test]
fn arrays_are_sorted_and_searched_with_the_programs_function() {
    let mut console = started();
    let mut random = Random(5);
    let mut values: Vec<u32> = (0..200).map(|_| random.below(500)).collect();
    let compare = with_compare(&mut console, &values);
    let (sp, count) = (console.cpu.r[reg::SP], values.len() as u32);
    call(&mut console, 0xA0, 0x31, &[DATA, count, 4, compare]);
    assert_eq!(console.cpu.r[reg::SP], sp);
    values.sort_unstable();
    let sorted: Vec<u32> = (0..count).map(|i| console.peek32(DATA + 4 * i)).collect();
    assert_eq!(sorted, values);
    for function in [0x35, 0x36] {
        for i in [0, 77, 199] {
            console.poke32(TEXT, values[i as usize]);
            let found = call(
                &mut console,
                0xA0,
                function,
                &[TEXT, DATA, count, 4, compare],
            );
            assert!(found >= DATA && found < DATA + 4 * count, "{found:x}");
            assert_eq!(console.peek32(found), values[i as usize]);
        }
        console.poke32(TEXT, 1000);
        let found = call(
            &mut console,
            0xA0,
            function,
            &[TEXT, DATA, count, 4, compare],
        );
        assert_eq!(found, 0);
        assert_eq!(console.cpu.r[reg::SP], sp);
    }
    // Nothing to do.
    call(&mut console, 0xA0, 0x31, &[DATA, 0, 4, compare]);
    assert_eq!(
        call(&mut console, 0xA0, 0x36, &[TEXT, DATA, 0, 4, compare]),
        0
    );
}

#[test]
fn elements_that_are_the_same_stay_in_order() {
    let mut console = started();
    let compare = with_compare(&mut console, &[2, 0, 1, 1, 2, 2, 1, 3]);
    call(&mut console, 0xA0, 0x31, &[DATA, 4, 8, compare]);
    let sorted: Vec<u32> = (0..8).map(|i| console.peek32(DATA + 4 * i)).collect();
    assert_eq!(sorted, [1, 1, 1, 3, 2, 0, 2, 2]);
}

#[test]
fn unknown_calls_are_seen() {
    let mut console = started();
    console.keep_printed_text();
    call(&mut console, 0xA0, 0x5F, &[]);
    assert!(console.printed_text().contains("A(5F)"));
}

/// The longer the text, the longer it takes: both for the program and for us.
#[test]
fn text_functions_take_time() {
    let mut console = started();
    console.memory.ram[0x10_0000..0x18_0000].fill(1);
    console.memory.ram[0x18_0000] = 0;
    console.memory.ram[0x18_1000..0x1F_0000].fill(2);
    let mut time = |number, args: &[u32]| {
        let (clock, start) = (console.clock, std::time::Instant::now());
        for (i, &arg) in args.iter().enumerate() {
            console.cpu.r[reg::A0 + i] = arg;
        }
        console.bios_call(number, 0x1000);
        assert!(start.elapsed().as_secs() < 5, "{number:x}");
        console.clock - clock
    };
    let (text, list) = (0x8010_0000, 0x8018_1000);
    assert!(time(0x1B, &[text + 0x8_0000]) < 100);
    for number in [0x15, 0x17, 0x1B, 0x1C, 0x1E, 0x20, 0x21, 0x22, 0x24] {
        let cycles = time(number, &[text, if number >= 0x20 { list } else { text }]);
        assert!(cycles > 0x8_0000, "{number:x}: {cycles}");
    }
}

/// Damaged tables in the kernel's memory, and arguments that make no sense: every call
/// comes to an end, and states go on the same.
#[test]
fn damage_in_the_kernel_does_no_harm() {
    let origin = state(&mut started());
    for_each_seed(|seed| {
        let mut random = Random(seed * 77 + 5);
        let mut console = started();
        assert!(console.load_state(&origin));
        for step in 0..200 {
            if step % 40 == 0 && random.below(2) == 0 {
                for _ in 0..random.below(60) {
                    let at = [
                        0x100 + random.below(0x60),
                        0x7400 + random.below(0xD00),
                        0xE000 + random.below(0x2000),
                    ][random.below(3) as usize];
                    let value = [
                        0,
                        u32::MAX,
                        random.next(),
                        0x8000_0000 | random.below(0x20_0000),
                    ][random.below(4) as usize];
                    console.poke32(at & !3, value);
                }
            }
            let number = match random.below(10) {
                0..5 => random.below(0xC0),
                5..8 => 0x100 + random.below(0x60),
                8 => 0x200 + random.below(0x20),
                _ => 0x300 + random.below(0x30),
            };
            for i in 0..6 {
                let arg = [
                    0,
                    u32::MAX,
                    random.next(),
                    random.below(0x20),
                    0x8000_0000 | random.below(0x1_0000),
                    0x801F_FFF0 + random.below(0x20),
                    0x1F80_03F0 + random.below(0x20),
                    random.below(0x3000),
                    0x8000_0000,
                    0x7FFF_FFFF,
                    0x80 * random.below(0x400),
                    TEXT + random.below(0x400),
                ][random.below(12) as usize];
                if i < 4 {
                    console.cpu.r[reg::A0 + i] = arg;
                } else {
                    let sp = console.cpu.r[reg::SP];
                    console.poke32(sp.wrapping_add(4 * i as u32), arg);
                }
            }
            if random.below(2) == 0 {
                let text = [
                    "bu00:A*",
                    "bu10:BB",
                    "cdrom:\\SYSTEM.CNF;1",
                    "cdrom:PSX.EXE;1",
                    "cdrom:*",
                    "bu00:",
                    "%s%-99999999d%n%*x%c",
                    "bu00000000000000000000010:??",
                    ":",
                    "0x",
                    "-o777",
                ][random.below(11) as usize];
                console.poke_bytes(TEXT, text.as_bytes());
                // Sometimes without an end.
                let end = if random.below(6) == 0 { 7 } else { 0 };
                console.poke8(TEXT + text.len() as u32, end);
                console.cpu.r[reg::A0] = TEXT;
            }
            console.cpu.r[reg::RA] = LOOP;
            let start = std::time::Instant::now();
            console.bios_call(number, 0x1000);
            if step % 16 == 0 {
                console.run_frame();
                let saved = state(&mut console);
                assert!(console.load_state(&saved));
                assert!(state(&mut console) == saved, "seed {seed}, step {step}");
            }
            let time = start.elapsed();
            assert!(time.as_secs() < 5, "seed {seed}, step {step}: {number:x}");
        }
    });
}

/// These two went on until the end of the world.
#[test]
fn damaged_tables_have_an_end() {
    for (at, value) in [
        (place::EVENTS + 4, u32::MAX),
        (place::THREADS + 4, u32::MAX),
        (place::USER_HEAP + 4, u32::MAX),
    ] {
        let mut console = started();
        console.poke32(place::USER_HEAP, 0xFFFF_FFF0);
        console.poke32(at, value);
        for (number, arg) in [(0x107, 0xF000_0001), (0x204, 0), (0x205, 0), (0x33, 0x10)] {
            let clock = console.clock;
            console.cpu.r[reg::A0] = arg;
            console.bios_call(number, 0x1000);
            assert!(console.clock - clock < 33_868_800, "{at:x} {number:x}");
        }
        console.run_frame();
    }
}

/// Writing a file is writing to the card: it is no longer a new one.
#[test]
fn a_card_is_not_new_after_a_file_was_written() {
    let mut console = started();
    assert_ne!(console.ports[0].card.flags & NEW, 0);
    console.cpu.cop0[12] = 0;
    let mut open = |mode| {
        console.poke_bytes(TEXT, b"bu00:BATEST\0");
        console.cpu.r[reg::A0] = TEXT;
        console.cpu.r[reg::A0 + 1] = mode;
        console.bios_call(0x132, 0x1000);
        console.cpu.r[reg::V0]
    };
    let file = open(0x0001_0200);
    assert!(file < 16);
    for (i, arg) in [file, DATA, 0x80].into_iter().enumerate() {
        console.cpu.r[reg::A0 + i] = arg;
    }
    console.bios_call(0x135, 0x1000);
    assert_eq!(console.cpu.r[reg::V0], 0x80);
    assert_eq!(console.ports[0].card.flags & NEW, 0);
}

#[test]
fn files_on_the_disc_are_found_one_after_the_other() {
    let mut console = started();
    let mut names = Vec::new();
    let mut found = call_with_name(&mut console, 0xB0, 0x42, "cdrom:\\*", DATA);
    while found != 0 {
        assert_eq!(found, DATA);
        names.push(String::from_utf8(console.text(DATA)).unwrap());
        assert!(console.peek32(DATA + 0x18) > 0);
        found = call(&mut console, 0xB0, 0x43, &[DATA]);
    }
    assert_eq!(names, ["GO.EXE;1", "SYSTEM.CNF;1"]);
    for (name, sector) in [
        ("cdrom:\\SYSTEM.CNF;1", 19),
        ("cdrom:SYS*", 19),
        ("cdrom:G?.EXE;1", 20),
    ] {
        let found = call_with_name(&mut console, 0xB0, 0x42, name, DATA);
        assert_eq!(
            (found, console.peek32(DATA + 0x20)),
            (DATA, sector),
            "{name}"
        );
    }
    assert_eq!(
        call_with_name(&mut console, 0xB0, 0x42, "cdrom:X*", DATA),
        0
    );
}

#[test]
fn the_kernel_has_a_name() {
    let mut console = started();
    let name = call(&mut console, 0xA0, 0xB4, &[2]);
    assert!(console.text(name).starts_with(b"Nostyra"), "{name:x}");
    let expected = [0, 0x400, 0, 0x200, 0, 0, 1, 1, 1];
    for (i, value) in expected.into_iter().enumerate() {
        assert_eq!(call(&mut console, 0xA0, 0xB4, &[6 + i as u32]), value);
    }
}

/// As `cpu/access-time` of ps1-tests prints it on a real console.
#[test]
fn numbers_are_printed_as_the_program_wants() {
    let mut console = started();
    console.keep_printed_text();
    console.poke_bytes(TEXT, b"%2d.%2-d|%-5d|%05d|%5.3d|%#x|%s\0");
    console.poke_bytes(TEXT + 0x80, b"end\0");
    let args = [TEXT, 5, 3, 42, 42, 7, 255, TEXT + 0x80];
    call(&mut console, 0xA0, 0x3F, &args);
    assert_eq!(console.printed_text(), " 5.3 |42   |00042|  007|0xff|end");
}

#[test]
fn widths_have_a_limit_wherever_they_come_from() {
    for (format, width, blanks_first) in [
        ("%*1d\0", 0x7FFF_FFFF, true),
        ("%*999999999999d\0", 0x8000_0000, false),
        ("%*d\0", 0x8000_0000, false),
        ("%*d\0", 0x7FFF_FFFF, true),
    ] {
        let mut console = started();
        console.keep_printed_text();
        console.poke_bytes(TEXT, format.as_bytes());
        call(&mut console, 0xA0, 0x3F, &[TEXT, width, 7]);
        let text = console.printed_text();
        assert_eq!(text.len(), 1000, "{format}, {width:x}");
        assert_eq!(text.starts_with(' '), blanks_first, "{format}, {width:x}");
    }
}

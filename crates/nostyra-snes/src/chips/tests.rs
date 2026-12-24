//! The chips as a game sees them, through the console's bus.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::SavedState;

use crate::cartridge::Cartridge;
use crate::console::Console;

const DATA: u32 = 0x20_8000;
const STATUS: u32 = 0x20_C000;

/// A console with a ROM that only loops, for one combination of header bytes.
pub(crate) fn console(
    map: u8,
    kind: u8,
    maker: u8,
    size: usize,
    fill: impl Fn(usize) -> u8,
) -> Console {
    let mut rom: Vec<u8> = (0..size).map(fill).collect();
    let bank = if map & 1 == 0 && map != 0x3A {
        0
    } else {
        0x8000
    };
    rom[bank..bank + 2].copy_from_slice(&[0x80, 0xFE]);
    let header = &mut rom[bank + 0x7FC0..bank + 0x8000];
    header.fill(0);
    header[..21].fill(b' ');
    (header[0x15], header[0x16], header[0x18], header[0x1A]) = (map, kind, 3, maker);
    header[0x1C..0x1E].fill(0xFF);
    header[0x3C..0x3E].copy_from_slice(&[0, 0x80]);
    // Any bytes make a runnable program; what it does is of no interest here.
    let firmware = |name: &str| {
        let size = match name {
            "dsp4.rom" => 0x2000,
            "st011.rom" => 0xD000,
            _ => 0x2_8000,
        };
        Some(
            (0..size)
                .map(|at: usize| ((at * 89) ^ (at >> 7)) as u8)
                .collect(),
        )
    };
    Console::new(&Cartridge::parse(&rom, firmware).unwrap())
}

fn write(console: &mut Console, address: u32, bytes: &[u8]) {
    for (at, &byte) in (address..).zip(bytes) {
        console.write_bus(at, byte);
    }
}

fn send(console: &mut Console, bytes: &[u8]) {
    for &byte in bytes {
        console.write_bus(DATA, byte);
    }
}

fn receive<const N: usize>(console: &mut Console) -> [u8; N] {
    std::array::from_fn(|_| console.read_bus(DATA))
}

fn words<const N: usize>(console: &mut Console) -> [i16; N] {
    std::array::from_fn(|_| i16::from_le_bytes(receive(console)))
}

/// Lets the chip work for a frame.
fn wait(console: &mut Console) {
    console.run_frame([0; 2], false);
}

#[test]
fn dsp1_multiplies_and_rotates() {
    let mut console = console(0x20, 0x03, 1, 1 << 19, |_| 0);
    send(&mut console, &[0x00, 0x00, 0x40, 0x00, 0x40]);
    assert_eq!(words(&mut console), [0x2000]);
    // A quarter turn, radius 0x1000: all sine, no cosine.
    send(&mut console, &[0x04, 0x00, 0x40, 0x00, 0x10]);
    let [sine, cosine] = words(&mut console);
    assert!((0xFFE..=0x1000).contains(&sine) && cosine.abs() <= 1);
}

#[test]
fn dsp2_mirrors_and_overlays_pixels() {
    let mut console = console(0x20, 0x05, 1, 1 << 19, |_| 0);
    send(&mut console, &[0x06, 3, 0x12, 0x34, 0x56]);
    assert_eq!(receive(&mut console), [0x65, 0x43, 0x21]);
    send(&mut console, &[0x03, 0x0F]);
    send(&mut console, &[0x05, 2, 0x12, 0x34, 0xF5, 0x6F]);
    assert_eq!(receive(&mut console), [0x15, 0x64]);
}

fn dsp3() -> Console {
    let mut console = console(0x30, 0x05, 0xB2, 1 << 19, |_| 0);
    send(&mut console, &[0x06, 20, 20]);
    console
}

#[test]
fn dsp3_unpacks_literals_and_copies() {
    let mut console = dsp3();
    // Symbols 41, 42 and a copy of length 2 + 1; one-bit leaves on four branches.
    let mut stream = String::from("00001000001 01 00100000001 00000000000");
    stream += "0 000 000 000 000";
    // 41, 42, copy with a distance of 5 in eight bits, 41.
    stream += "000 001 010 0 00000101 000";
    let bits: Vec<u16> = stream
        .bytes()
        .filter(|b| *b != b' ')
        .map(|b| u16::from(b - b'0'))
        .collect();
    let mut stream = bits
        .chunks(16)
        .map(|bits| bits.iter().fold(0, |word, bit| word << 1 | bit) << (16 - bits.len()));
    send(&mut console, &[0x38, 4, 0, 4, 0]);
    let mut output = Vec::new();
    while console.read_bus(STATUS) != 0x84 {
        if console.read_bus(STATUS) == 0xC0 {
            send(&mut console, &stream.next().unwrap_or(0).to_le_bytes());
        } else {
            output.extend(words::<1>(&mut console).map(|word| word as u16));
        }
    }
    assert_eq!(output, [0x41, 0x42, 0x8003, 5, 0x41]);
}

#[test]
fn dsp3_finds_the_way_around_an_obstacle() {
    let mut console = dsp3();
    send(&mut console, &[0x3E, 10, 10]);
    assert_eq!(words(&mut console), [210]);
    send(&mut console, &[0x1E, 0, 2]);
    // Straight up is blocked, everything else costs 1.
    let mut asked = Vec::new();
    loop {
        let [cell] = words(&mut console);
        if cell == -1 {
            break;
        }
        asked.push(cell);
        send(&mut console, &[0, if cell == 190 { 255 } else { 1 }]);
    }
    assert_eq!(asked.len(), 18);
    assert_eq!(asked[..4], [190, 170, 191 - 20, 211 - 20]);
    send(&mut console, &[0, 2]);
    let mut costs = std::collections::BTreeMap::new();
    for _ in 0..18 {
        let [low, high, cost] = receive(&mut console);
        costs.insert(u16::from_le_bytes([low, high]), cost);
    }
    assert_eq!(words(&mut console), [-1]);
    // The cell behind the obstacle takes one step more.
    assert_eq!((costs[&190], costs[&170], costs[&171]), (255, 3, 2));
}

#[test]
fn cx4_copies_from_rom_into_its_ram() {
    let mut console = console(0x20, 0xF3, 1, 1 << 20, |at| at as u8);
    write(
        &mut console,
        0x7F40,
        &[0x34, 0x92, 3, 0x10, 0, 0x00, 0x61, 0],
    );
    wait(&mut console);
    let copied: [u8; 16] = std::array::from_fn(|i| console.read_bus(0x6100 + i as u32));
    assert_eq!(copied, std::array::from_fn(|i| 0x34 + i as u8));
}

#[test]
fn superfx_runs_a_program() {
    // IBT R1,#7; IBT R2,#6; WITH R1; TO R3; FROM R1; MULT R2; STOP; NOP.
    let program = [0xA1, 7, 0xA2, 6, 0x13, 0xB1, 0x82, 0x00, 0x01];
    let mut console = console(0x20, 0x13, 1, 1 << 19, |at| {
        program.get(at.wrapping_sub(0x8000)).copied().unwrap_or(1)
    });
    write(&mut console, 0x303A, &[0x18]);
    write(&mut console, 0x3034, &[1]);
    write(&mut console, 0x301E, &[0x00, 0x80]);
    wait(&mut console);
    write(&mut console, 0x303A, &[0]);
    assert_eq!(
        [console.read_bus(0x3006), console.read_bus(0x3007)],
        [42, 0]
    );
}

#[test]
fn sa1_shares_memory_with_the_console() {
    let mut console = console(0x23, 0x35, 1, 1 << 20, |_| 0);
    write(&mut console, 0x2229, &[0xFF]);
    write(&mut console, 0x3010, &[0xAB, 0xCD]);
    assert_eq!(
        [console.read_bus(0x3010), console.read_bus(0x3011)],
        [0xAB, 0xCD]
    );
}

#[test]
fn srtc_keeps_the_date_it_was_given() {
    let mut console = console(0x35, 0x55, 1, 5 << 20, |_| 0);
    // Set 1999-12-24, 23:58:30.
    for digit in [0xE, 0, 0, 3, 8, 5, 3, 2, 4, 2, 12, 9, 9, 9] {
        console.write_bus(0x2801, digit);
    }
    console.write_bus(0x2801, 0xD);
    let digits: [u8; 13] = std::array::from_fn(|_| console.read_bus(0x2800));
    assert_eq!(digits, [15, 0, 3, 8, 5, 3, 2, 4, 2, 12, 9, 9, 9]);
    assert!(!console.clock_memory().is_empty());
}

#[test]
fn st010_measures_a_distance() {
    let mut console = console(0x30, 0xF6, 1, 1 << 20, |_| 0);
    write(&mut console, 0x68_0000, &[3, 0, 4, 0]);
    write(&mut console, 0x68_0020, &[4, 0x80]);
    assert_eq!(console.read_bus(0x68_0010), 5);
    assert_eq!(console.read_bus(0x68_0021) & 0x80, 0, "ready again");
}

/// Every chip goes on from a save state exactly as it would have without one.
#[test]
fn chips_continue_from_a_save_state() {
    let boards = [
        (0x20, 0x03, 1, 19),
        (0x20, 0x05, 1, 19),
        (0x30, 0x05, 0xB2, 19),
        (0x20, 0x13, 1, 20),
        (0x30, 0x25, 1, 20),
        (0x23, 0x35, 1, 20),
        (0x32, 0x45, 1, 21),
        (0x3A, 0xF9, 1, 21),
        (0x20, 0xF3, 1, 20),
        (0x30, 0xF6, 1, 20),
        (0x30, 0x03, 1, 19),
        (0x30, 0xF6, 1, 19),
        (0x30, 0xF5, 1, 20),
    ];
    for (map, kind, maker, size) in boards {
        let mut console = console(map, kind, maker, 1 << size, |at| {
            ((at * 7) ^ (at >> 5)) as u8
        });
        let mut seed = 1u32;
        let drive = |console: &mut Console, seed: &mut u32| {
            let mut answers = Vec::new();
            for _ in 0..3000 {
                *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let (value, pick) = ((*seed >> 24) as u8, *seed >> 8 & 0xFFFF);
                let address = match pick % 8 {
                    0..=2 => DATA,
                    3 if kind == 0xF6 => 0x60_0000 + pick / 8 % 2,
                    3 if kind == 0xF5 => 0x3800 + pick / 8 % 6,
                    3 => 0x3000 + pick / 8 % 0x40,
                    4 => 0x4800 + pick / 8 % 0x43,
                    5 => 0x6000 + pick / 8 % 0x2000,
                    6 => 0x68_0000 + pick / 8 % 0x30,
                    _ => 0x2200 + pick / 8 % 0x5A,
                };
                // Interrupts would run into the empty ROM.
                if value & 1 == 0 && !matches!(address, 0x2200..=0x2202) {
                    console.write_bus(address, value);
                } else {
                    answers.push(console.read_bus(address));
                }
            }
            wait(console);
            answers
        };
        drive(&mut console, &mut seed);
        let mut state = vec![0; console.state_size()];
        assert!(console.save_state(&mut state));
        let mut again = seed;
        let first = drive(&mut console, &mut seed);
        assert!(console.load_state(&state));
        let second = drive(&mut console, &mut again);
        assert!(first == second, "chip type {kind:#04x}");
    }
}

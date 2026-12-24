//! What `fuzz_tests` runs on the 7800: a program that writes anything anywhere, with lists of
//! objects that are random as well.

use crate::bus7800::Bus;
use crate::console7800::Console7800;
use crate::fuzz_tests::{rom, Random};
use crate::libretro_core::Console;

/// The type in the header, the size, and whether it is for PAL.
pub const CARTS: &[(u16, usize, bool)] = &[
    (0, 0xC000, false),
    (0, 0xC000, true),
    // With the sound chip at each of its places.
    (1 << 0, 0x4000, false),
    (1 << 6 | 1 << 2, 0x8000, false),
    // Banks with each kind of thing at $4000.
    (1 << 1, 0x2_0000, false),
    (1 << 1 | 1 << 0, 0x2_0000, false),
    (1 << 1 | 1 << 2, 0x2_0000, false),
    (1 << 1 | 1 << 3, 0x2_4000, false),
    (1 << 1 | 1 << 4 | 1 << 10, 0x2_0000, false),
    (1 << 1 | 1 << 5 | 1 << 15, 0x4_0000, true),
    (1 << 1 | 1 << 7, 0x2_0000, false),
    (1 << 8, 0x2_0000, false),
    (1 << 9, 0x1_0000, false),
];

/// Like the one for the 2600, but it waits for the picture's beginning and end, too. The
/// interrupt changes a colour a line later.
const PROGRAM: &[u8] = &[
    0xA2, 0xFF, 0x9A, // 0xFD00: ldx #0xFF, txs
    0xA0, 0x00, // 0xFD03: ldy #0
    0xA2, 0x3C, // ldx #60
    0xB5, 0x90, // 0xFD07: lda 0x90,x
    0x85, 0x80, // sta 0x80
    0xB5, 0x91, // lda 0x91,x
    0x85, 0x81, // sta 0x81
    0xB5, 0x92, // lda 0x92,x
    0x91, 0x80, // sta (0x80),y
    0x45, 0x0C, // eor 0xC
    0x65, 0x28, // adc 0x28
    0x4D, 0x84, 0x02, // eor 0x284
    0x6D, 0x80, 0x02, // adc 0x280
    0x45, 0x08, // eor 8
    0x71, 0x82, // adc (0x82),y
    0x45, 0x85, // eor 0x85
    0x85, 0x85, // sta 0x85
    0xB4, 0x93, // ldy 0x93,x
    0x88, // 0xFD27: dey
    0xD0, 0xFD, // bne 0xFD27
    0xCA, 0xCA, 0xCA, 0xCA, // dex, four times
    0x10, 0xD7, // bpl 0xFD07
    0xAD, 0x84, 0x02, // 0xFD30: lda 0x284
    0xD0, 0xFB, // bne 0xFD30
    0x24, 0x28, // 0xFD35: bit 0x28
    0x10, 0xFC, // bpl 0xFD35
    0x24, 0x28, // 0xFD39: bit 0x28
    0x30, 0xFC, // bmi 0xFD39
    0x4C, 0x03, 0xFD, // jmp 0xFD03
    0x48, // 0xFD40: pha
    0xE6, 0x86, // inc 0x86
    0xA5, 0x86, // lda 0x86
    0x85, 0x24, // sta 0x24
    0x85, 0x20, // sta 0x20
    0x68, // pla
    0x40, // rti
];
const NMI: u8 = 0x40;

pub fn cartridge(index: usize) -> Console {
    let (kind, size, is_pal) = CARTS[index];
    let mut file = vec![0; 128];
    file[1..10].copy_from_slice(b"ATARI7800");
    file[53..55].copy_from_slice(&kind.to_be_bytes());
    file[57] = is_pal.into();
    file.extend(rom(size, PROGRAM, NMI));
    Console::Atari7800(Box::new(Console7800::new(&file, None).unwrap()))
}

fn address(random: &mut Random) -> u16 {
    let low = random.next() as u16;
    match random.next() % 20 {
        0..=5 => 0x20 | low & 0x1F,
        6..=8 => 0x15 + low % 6,
        9..=10 => 0x280 | low & 0x1F,
        11 => 0x3C,
        12..=13 => [0x4000, 0x440, 0x450, 0x800][usize::from(low >> 8 & 3)] | low & 0xF,
        14 => 0x8000 | low,
        15 => 0xFF80 | low & 7,
        16 => 0x4000 | low & 0x3FFF,
        17 => 0x480 | low & 0x7F,
        _ => 0x1800 | low & 0x7FF,
    }
}

/// Something new to do and to show.
pub fn new_list(bus: &mut Bus, random: &mut Random) {
    let mut set = |at: u16, value: u8| bus.memory.write(at, value);
    for entry in 0..16 {
        let to = address(random);
        let [low, high] = to.to_le_bytes();
        let mut value = random.next() as u8;
        if to == 0x3C && random.next() & 7 != 0 {
            // Mostly there is a picture.
            value = value & 0x9F | 0x40;
        }
        let wait = random.next() as u8 & 0x1F | 1;
        for (at, byte) in [low, high, value, wait].into_iter().enumerate() {
            set(0x2090 + 4 * entry + at as u16, byte);
        }
    }
    let from = match address(random) {
        // The timer would end the wait for it.
        at if at & 0xFF80 == 0x280 => 0x1830,
        at => at,
    };
    let [low, high] = from.to_le_bytes();
    set(0x2082, low);
    set(0x2083, high);
    // Zones are anywhere in the first two pages, their objects in the next ones.
    for at in 0..0x100 {
        set(0x1800 + 3 * at, random.next() as u8);
        set(0x1801 + 3 * at, 0x1C | random.next() as u8 & 3);
        set(0x1802 + 3 * at, random.next() as u8);
    }
    for at in 0..0x400 {
        let value = random.next();
        set(
            0x1C00 + at,
            if value & 0x700 == 0 { 0 } else { value as u8 },
        );
    }
    bus.maria.zones = 0x1800 + 3 * (random.next() as u16 & 0x3F);
}

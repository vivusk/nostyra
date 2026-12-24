//! Random programs that use everything a console has.

use crate::system::System;

pub struct Random(pub u64);

impl Random {
    pub fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % end
    }
    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    pub fn byte(&mut self) -> u8 {
        self.below(0x100) as u8
    }
    pub fn word(&mut self) -> u16 {
        self.below(0x1_0000) as u16
    }
    pub fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

pub struct Cartridge {
    pub system: System,
    pub rom: Vec<u8>,
}

/// Half of it zeros, so that not everything is noise.
fn random_rom(r: &mut Random, size: usize) -> Vec<u8> {
    (0..size)
        .map(|_| if r.chance(50) { 0 } else { r.byte() })
        .collect()
}

/// Delays, waiting loops and calculations for any Z80 at address `at`.
fn z80_piece(r: &mut Random, at: usize) -> Vec<u8> {
    let n = r.byte();
    let [low, high] = ((at + 2) as u16).to_le_bytes();
    match r.below(17) {
        0 => vec![0x06, n, 0x10, 0xFE],
        1 => {
            let register = r.pick(&[0, 1, 2, 3, 4, 5, 7]) << 3;
            vec![0x06 | register, n, 0x05 | register, 0x20, 0xFD]
        }
        2 => vec![0x01, n, n & 3, 0x0B, 0x78, 0xB1, 0x20, 0xFB],
        3 => vec![0x11, n, n & 3, 0x1B, 0x7A, 0xB3, 0x20, 0xFB],
        4 => vec![0xFB, 0x06, n, 0x10, 0xFE],
        5 => vec![r.pick(&[0xF3, 0xFB])],
        // Loops that count out of sight, or watch the refresh counter.
        6 => vec![0x06, n, 0xD9, 0x23, 0xD9, 0x78, 0xB7, 0x05, 0x20, 0xF8],
        7 => vec![0xED, 0x5F, 0xE6, 0x20, 0x28, 0xFA],
        8 => vec![
            0x80 | n & 0x3F,
            r.pick(&[0x3C, 0x14, 0x2D, 0x07, 0x27, 0x2F]),
        ],
        9 => vec![0x06, n | 1, 0xC5, 0xC1, 0x7E, 0x10, 0xFB],
        10 => vec![0x0E, n, 0x0D, 0x79, 0xFE, 3, 0x30, 0xFA],
        11 => vec![0x0E, n, 0x0D, 0xC2, low, high],
        12 => vec![0x3E, n, 0xD6, 1, 0x20, 0xFC],
        13 => vec![0xDD, 0x2E, n, 0xDD, 0x2D, 0x20, 0xFC],
        14 => vec![0x08, 0x3C, 0x08, 0xD9, 0x23, 0x03, 0xD9],
        15 => vec![0xCB, 0x40 | n & 0x3F, 0xF5, 0xF1],
        _ => vec![0x21, n, 0xC0, 0x34, 0x7E],
    }
}

/// Appends pieces and a jump back to the first one; `base` is where the program will be.
fn z80_loop(
    program: &mut Vec<u8>,
    base: usize,
    pieces: usize,
    mut piece: impl FnMut(usize) -> Vec<u8>,
) {
    let start = (base + program.len()) as u16;
    for _ in 0..pieces {
        program.extend(piece(base + program.len()));
    }
    program.push(0xC3);
    program.extend(start.to_le_bytes());
}

pub fn eight_bit(r: &mut Random) -> Cartridge {
    let system = r.pick(&[
        System::Sms,
        System::Sms,
        System::Sms,
        System::GameGear,
        System::Sg1000,
    ]);
    let size = r.pick(&[0x8000, 0xC000, 0x1_0000, 0x2_0000]);
    let mut rom = random_rom(r, size);
    rom[0x7FF0..0x7FF8].copy_from_slice(b"TMR SEGA");
    rom[0x7FFF] = r.pick(&[0x3C, 0x4C]);
    if system != System::Sg1000 && r.chance(15) {
        // The mark of Codemasters' own board.
        rom[0x7FE6..0x7FEA].copy_from_slice(&[0x34, 0x12, 0xCC, 0xED]);
    }
    let command = |low: u8, high: u8| [0x3E, low, 0xD3, 0xBF, 0x3E, high, 0xD3, 0xBF];
    let mode = r.pick(&[0x04, 0x04, 0x06, 0x14, 0x16, 0x00, 0x02]);
    let mut program = vec![
        0x31,
        0xF0,
        if system == System::Sg1000 { 0xC3 } else { 0xDF },
    ];
    program.extend(command(mode, 0x80));
    program.extend(command(0x40 | r.byte() & 0x3B, 0x81));
    for register in 2..11 {
        program.extend(command(r.byte(), 0x80 | register));
    }
    program.extend([0x21, r.byte(), 0xC0, 0xFB]);
    let count = 12 + r.below(40);
    z80_loop(&mut program, 0x80, count, |at| match r.below(20) {
        // Wait for a bit of the status, for ever or for some time.
        0 => vec![
            0xDB,
            0xBF,
            0xE6,
            r.pick(&[0x80, 0x40, 0x20, 0x1F]),
            0x28,
            0xFA,
        ],
        1 => vec![
            0x0E,
            r.byte(),
            0xDB,
            0xBF,
            0xE6,
            0x80,
            0x20,
            3,
            0x0D,
            0x20,
            0xF7,
        ],
        // Wait for a line.
        2 | 3 => vec![0xDB, 0x7E, 0xFE, r.byte() % 0xC8, 0x20, 0xFA],
        4 => vec![
            0x3E, 0xFF, 0xD3, 0x3F, 0x3E, 0x55, 0xD3, 0x3F, 0xDB, 0x7F, 0x77,
        ],
        5..8 => {
            let register = r.pick(&[0, 0, 1, 1, 8, 9, 10, 10, 2, 5, 6, 7]);
            let value = match register {
                0 => mode ^ r.byte() & r.pick(&[0x10, 0x30, 0xC0, 8, 0xFF]),
                1 => 0x40 | r.byte(),
                10 => r.byte() % 60,
                _ => r.byte(),
            };
            command(value, 0x80 | register).to_vec()
        }
        8 | 9 => {
            // Video memory or colours.
            let place = if r.chance(70) {
                0x40 | r.byte() & 0x3F
            } else {
                0xC0
            };
            let mut piece = command(r.byte(), place).to_vec();
            piece.extend([0x06, 1 + r.byte() % 60, 0x7D, 0xD3, 0xBE, 0x2C, 0x10, 0xFA]);
            piece
        }
        10 => vec![0xFB, 0x76],
        11 => vec![0x3A, 0x10, 0xC0, 0x4F, 0x3A, 0x10, 0xC0, 0xB9, 0x28, 0xFA],
        12 | 13 => vec![0x3E, r.byte(), 0xD3, r.pick(&[0x7F, 0x7F, 0x06])],
        14 | 15 => {
            let register = r.pick(&[0x0E, 0x10, 0x20, 0x21, 0x26, 0x30, 0x36, 1, 3]);
            let mut piece = vec![0x3E, 1 + r.byte() % 3, 0xD3, 0xF2, 0xDB, 0xF2];
            piece.extend([0x3E, register, 0xD3, 0xF0, 0x3E, r.byte(), 0xD3, 0xF1]);
            piece
        }
        16 if system != System::Sg1000 => {
            let register = r.pick(&[0xFC, 0xFE, 0xFF]);
            vec![0x3E, r.byte(), 0x32, register, 0xFF, 0x32, r.byte(), 0x80]
        }
        17 => vec![0xDB, 0xBE, 0x77, 0xDB, 0xDC, 0xDB, 0xDD],
        _ => z80_piece(r, at),
    });
    rom[0x80..0x80 + program.len()].copy_from_slice(&program);
    rom[..6].copy_from_slice(&[0xF3, 0xED, 0x56, 0xC3, 0x80, 0]);
    // Interrupt: count and, mostly, read the status.
    let status = if r.chance(95) { [0xDB, 0xBF] } else { [0; 2] };
    rom[0x38..0x40].copy_from_slice(&[0xF5, 0x3A, 0x10, 0xC0, 0x3C, 0x32, 0x10, 0xC0]);
    rom[0x40..0x42].copy_from_slice(&status);
    rom[0x42..0x46].copy_from_slice(&[0xF1, 0xFB, 0xED, 0x4D]);
    rom[0x66..0x68].copy_from_slice(&[0xED, 0x45]);
    Cartridge { system, rom }
}

/// The Mega Drive's sound program.
fn sound_program(r: &mut Random) -> Vec<u8> {
    let mut program = vec![0xF3, 0xED, 0x56, 0x31, 0xF0, 0x1F, 0xC3, 0x50, 0];
    program.resize(0x38, 0);
    program.extend([
        0xF5, 0x3A, 0x10, 0x1F, 0x3C, 0x32, 0x10, 0x1F, 0xF1, 0xFB, 0xC9,
    ]);
    program.resize(0x50, 0);
    // The bank: ROM, a cartridge's chip, or now and then the 68000's RAM.
    program.extend([0x21, 0, 0x60]);
    let work_ram = r.chance(15);
    for _ in 0..9 {
        let bit = work_ram || r.chance(25);
        program.extend([0x36, bit.into()]);
    }
    program.extend([0x21, r.byte(), 0x1E, 0xFB]);
    let count = 8 + r.below(30);
    let write = |half: u8, register: u8, value: u8| {
        let (address, data) = (half * 2, half * 2 + 1);
        vec![
            0x3E, register, 0x32, address, 0x40, 0x3E, value, 0x32, data, 0x40,
        ]
    };
    z80_loop(&mut program, 0, count, |at| match r.below(16) {
        0 | 1 => vec![0x3A, 0, 0x40, 0xE6, r.pick(&[1, 2, 3]), 0x28, 0xF9],
        2 => vec![0x3A, 0, 0x40, 0xE6, 0x80, 0x20, 0xF9],
        3 | 4 => write(
            0,
            r.pick(&[0x22, 0x24, 0x25, 0x26, 0x28, 0x28, 0x2B]),
            r.byte(),
        ),
        5 => write(0, 0x27, 0x0F | r.byte() & 0xF0),
        6 | 7 => write(r.byte() & 1, 0x30 + r.byte() % 0x88, r.byte()),
        8 => write(0, 0x2A, r.byte()),
        9 => vec![0x3A, r.byte(), 0x80 | r.byte(), 0x86, 0x77],
        10 => vec![0x3E, r.byte(), 0x32, 0x11, 0x7F],
        11 => vec![0x76],
        12 => vec![0x3A, 0x10, 0x1F, 0x4F, 0x3A, 0x10, 0x1F, 0xB9, 0x28, 0xFA],
        13 => vec![
            0x06,
            r.byte(),
            0x3A,
            r.byte(),
            0x90,
            0xE6,
            0,
            0xB7,
            0x10,
            0xF8,
        ],
        _ => z80_piece(r, at),
    });
    program
}

/// A program for the chip of Virtua Racing: waiting loops among nonsense.
fn svp_program(r: &mut Random) -> Vec<u16> {
    let mut program = Vec::new();
    for _ in 0..30 {
        let start = 0x400 + program.len() as u16;
        match r.below(4) {
            0 => {
                // Wait for a message, or for ever.
                let condition = r.pick(&[0x4C00, 0x4C50, 0x4D50]);
                program.extend([0x0038, 0xA800, 0x0002, condition, start]);
            }
            1 => {
                program.push(0x0038);
                program.extend(vec![0x0012; r.below(20)]);
                program.extend([0x4C50, start]);
            }
            _ => program.extend((0..6).map(|_| r.word() & r.pick(&[0x3FF, 0xFFFF]))),
        }
    }
    program.extend([0x4C00, 0x400]);
    program
}

/// Product numbers and header entries for every way to connect a serial chip, for the
/// cartridges with two more ports, and one with both.
const BOARDS: [&[u8]; 10] = [
    b"MK-1215",
    b"T-50176",
    b"T-081326",
    b"T-081276",
    b"T-81576",
    b"T-120106",
    b"T-120146",
    b"T-120066",
    b"T-120096",
    b"SERIAL",
];

pub fn mega_drive(r: &mut Random) -> Cartridge {
    let mut rom = random_rom(r, 0x4_0000);
    rom[..0x200].fill(0);
    rom[0x1F0] = r.pick(b"UUJE");
    rom[0x191] = r.pick(b"66J ");
    let svp = r.chance(15);
    let board = (!svp && r.chance(40)).then(|| r.pick(&BOARDS));
    if svp {
        rom[0x1C8..0x1CA].copy_from_slice(b"SV");
        for (at, word) in svp_program(r).into_iter().enumerate() {
            rom[0x800 + at * 2..][..2].copy_from_slice(&word.to_be_bytes());
        }
    } else if board == Some(b"SERIAL") {
        rom[0x1B0..0x1B4].copy_from_slice(b"RA\xE8\x40");
    } else if let Some(number) = board {
        rom[0x183..][..number.len()].copy_from_slice(number);
    } else if r.chance(50) {
        rom[0x1B0..0x1BC].copy_from_slice(b"RA\xF8\x20\x00\x20\x00\x01\x00\x20\xFF\xFF");
    }
    let sound = sound_program(r);
    rom[0x3000..0x3000 + sound.len()].copy_from_slice(&sound);

    let set = |word: u16| vec![0x33FC, word, 0xC0, 4];
    let address = |long: usize| vec![0x23FC, (long >> 16) as u16, long as u16, 0xC0, 4];
    let bus = |on: u16| vec![0x33FC, on << 8, 0xA1, 0x1100];
    let v30 = if r.chance(20) { 8 } else { 0 };
    let modes = [
        0x04 | r.pick(&[0, 0x10]),
        0x54 | v30 | r.pick(&[0, 0x20, 0x20]),
    ];
    // Load the sound program and start it.
    #[rustfmt::skip]
    let mut program = vec![
        0x33FC, 0x0100, 0xA1, 0x1100, 0x33FC, 0x0100, 0xA1, 0x1200, 0x41F9, 0, 0x3000,
        0x43F9, 0xA0, 0, 0x303C, sound.len() as u16 - 1, 0x12D8, 0x51C8, 0xFFFC,
        0x33FC, 0, 0xA1, 0x1200, 0x4E71, 0x4E71, 0x33FC, 0, 0xA1, 0x1100,
        0x33FC, 0x100, 0xA1, 0x1200,
    ];
    program.extend(set(0x8000 | modes[0]));
    program.extend(set(0x8100 | modes[1]));
    for register in [2, 3, 4, 5, 7, 10, 11, 12, 13, 16, 17, 18] {
        let mask = match register {
            10 => 0x3F,
            12 => 0x89,
            _ => 0xFF,
        };
        program.extend(set(0x8000 | register << 8 | r.word() & mask));
    }
    program.extend(set(0x8F02));
    program.extend([0x41F9, 0xFF, 0x1000]);
    let start = program.len();
    program.extend([0x46FC, 0x2000]);
    for _ in 0..10 + r.below(40) {
        let n = r.word();
        let piece = match r.below(34) {
            // Wait for a bit of the status, for ever or for some time.
            0 | 1 => vec![
                0x3039,
                0xC0,
                4,
                0x0240,
                1 << r.below(4),
                r.pick(&[0x67F4, 0x66F4]),
            ],
            2 => {
                let mask = 1 << r.below(10);
                vec![
                    0x323C,
                    n & 0xFF,
                    0x3039,
                    0xC0,
                    4,
                    0x0240,
                    mask,
                    0x6604,
                    0x51C9,
                    0xFFF2,
                ]
            }
            3 => vec![0x0839, n & 3, 0xC0, 5, 0x51CA, 0xFFF6],
            // Wait for a line.
            4 | 5 => vec![0x0C39, n % 0xDF, 0xC0, 8, 0x66F6],
            6 => vec![0x303C, n % 2000, 0x51C8, 0xFFFE],
            7 => vec![0x303C, n % 400 + 1, 0x5340, 0x66FC],
            8 => vec![0x203C, 0, n % 400 + 1, 0x5380, 0x66FC],
            9 => vec![0x4E72, 0x2000],
            10 => vec![0x3039, 0xFF, 0x100, 0xB079, 0xFF, 0x100, 0x67F8],
            11..14 => {
                let register = r.pick(&[0, 1, 7, 10, 11, 12, 13, 2, 4, 5, 16, 17, 18]);
                let value = match register {
                    0 => modes[0] ^ n & 0x32,
                    1 => modes[1] ^ n & r.pick(&[0x08, 0x20, 0x40, 0x78]),
                    10 => n & 0x3F,
                    12 => n & 0x8F,
                    _ => n & 0xFF,
                };
                set(0x8000 | register << 8 | value)
            }
            14 | 15 => {
                // Video memory, colours or scrolling, written or read.
                let kind = r.pick(&[0x4000_0000, 0xC000_0000, 0x4000_0010, 0, 0x20, 0x10]);
                let mut piece = address(kind | r.below(0x2000) << 17);
                let access = if kind >> 30 != 0 { 0x33C1 } else { 0x3639 };
                piece.extend([0x323C, n % 40, access, 0xC0, 0, 0x51C9, 0xFFF8]);
                piece
            }
            16..19 => {
                // Copies from RAM, ROM or the chip's memory, fills, copies within.
                let length = if r.chance(5) { n } else { n % 300 + 1 };
                let from = r.pick(&[0x7F, 0x7F, 0x01, if svp { 0x18 } else { 0 }, 0x80, 0xC0]);
                let mut piece = set(0x9300 | length & 0xFF);
                piece.extend(set(0x9400 | length >> 8));
                piece.extend(set(0x9500 | r.word() & 0xFF));
                piece.extend(set(0x9600 | r.word() & 0xFF));
                piece.extend(set(0x9700 | from));
                let to = r.pick(&[0x4000_0080, 0x4000_0080, 0xC000_0080, 0x4000_0090]);
                piece.extend(address(to | r.below(0x2000) << 17 | r.below(2)));
                if from == 0x80 {
                    piece.extend([0x33FC, n, 0xC0, 0]);
                }
                piece
            }
            19 => {
                let mut piece = bus(1);
                piece.extend([0x1039, 0xA0, n & 0x1FFF, 0x13C0, 0xA0, 0x1F00]);
                piece.extend(bus(0));
                piece
            }
            20 | 21 => {
                let register = r.pick(&[0x24, 0x26, 0x27, 0x28, 0x2A, 0x30 + n % 0x80]);
                let mut piece = bus(1);
                piece.extend([0x13FC, register, 0xA0, 0x4000, 0x13FC, r.word() & 0xFF]);
                piece.extend([0xA0, 0x4001, 0x1239, 0xA0, 0x4000]);
                piece.extend(bus(0));
                piece
            }
            22 => vec![0x13FC, n & 0xFF, 0xC0, 0x11],
            // The pads.
            23 => vec![
                0x13FC,
                0x40,
                0xA1,
                9,
                0x13FC,
                n & 0x40,
                0xA1,
                3,
                0x1039,
                0xA1,
                3,
                0x20C0,
            ],
            24 => vec![0x46FC, 0x2000 | (n & 7) << 8],
            // USP as a counter in a waiting loop.
            25 => vec![
                0x4E68, 0x5288, 0x4E60, 0x41F9, 0xFF, 0x1000, 0x3039, 0xC0, 4, 0x0240, 8, 0x67E8,
            ],
            26 => vec![
                0xD040 | (n & 3) << 9,
                0xC141,
                0xE358,
                0x4840,
                0x5287,
                0xC100,
                0x8100,
            ],
            27 => vec![0x3039, 0xC0, 8, 0x30C0, 0x41F9, 0xFF, 0x1000],
            // What the Z80 may look at through its bank, and the bank of battery memory.
            28 => vec![0x33C0, 0xFF, 0x8000 | n & 0xFF, 0x5279, 0xFF, 0xFF00],
            29 => vec![0x13FC, n & 3, 0xA1, 0x30F1],
            // Cartridges: the lines of a serial chip or port, or the registers of the SVP.
            30.. if svp => vec![
                0x3039,
                0xA1,
                0x5000 | n & 6,
                0x33C0,
                0x30,
                n & !1,
                0x33FC,
                n,
                0xA1,
                0x5000,
            ],
            _ => {
                let place = r.pick(&[0x20, 0x30, 0x38]);
                let lines = r.pick(&[0, 1, 2, 3, 0x40, 0x80, 0xC0]);
                let odd = r.pick(&[0, 1, 1]);
                vec![
                    0x13FC,
                    lines,
                    place,
                    odd,
                    0x13FC,
                    lines ^ 3,
                    place,
                    odd,
                    0x1039,
                    place,
                    odd,
                    0x20C0,
                ]
            }
        };
        program.extend(piece);
    }
    let back = 0x1_0000 - ((program.len() - start) * 2 + 2);
    program.extend([0x6000, back as u16]);
    put(&mut rom, 0x200, &program);

    // Every exception returns; the interrupts count, and may touch the video chip.
    put(&mut rom, 0x1F8, &[0x4E73]);
    for vector in 2..64 {
        put(&mut rom, vector * 4, &[0, 0x1F8]);
    }
    put(&mut rom, 0, &[0xFF, 0xF000, 0, 0x200]);
    for (vector, at) in [(28, 0x2000), (30, 0x2100)] {
        put(&mut rom, vector * 4, &[0, at as u16]);
        let mut handler = vec![0x5279, 0xFF, 0x100];
        if r.chance(30) {
            handler.extend(set(0x8700 | r.word() & 0x3F));
        }
        if r.chance(30) {
            handler.extend([0x33F9, 0xC0, 4, 0xFF, 0x104]);
        }
        handler.push(0x4E73);
        put(&mut rom, at, &handler);
    }
    Cartridge {
        system: System::MegaDrive,
        rom,
    }
}

fn put(rom: &mut [u8], at: usize, words: &[u16]) {
    for (cell, word) in rom[at..].as_chunks_mut::<2>().0.iter_mut().zip(words) {
        *cell = word.to_be_bytes();
    }
}

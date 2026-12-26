//! Programs of random instructions. They come out the same everywhere, so the states that
//! they leave behind tell whether two computers calculate alike. Used by the tests and by
//! the WebAssembly harness.

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_dreamcast_libretro::console::Console;

const CODE_AT: u32 = 0x8C01_0000;
const DATA_AT: u32 = 0x8C01_4000;
/// Behind what the program reads: it stores downwards from here.
const RESULTS_AT: u32 = DATA_AT + 0x1_0000;
/// Instructions in the loop, few enough for one jump back.
const LENGTH: usize = 1900;

pub struct Random(pub u32);

impl Random {
    /// xorshift32.
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    pub fn below(&mut self, limit: u32) -> u32 {
        (self.next() >> 8) % limit
    }

    fn pick(&mut self, from: &[u16]) -> u16 {
        from[self.below(from.len() as u32) as usize]
    }
}

/// An ELF file with one part.
pub fn elf(address: u32, bytes: &[u8]) -> Vec<u8> {
    let size = bytes.len() as u32;
    let mut file = b"\x7FELF\x01\x01\x01".to_vec();
    file.resize(16, 0);
    // A program for the SH; where it begins, and one entry of 32 bytes that says what goes
    // where.
    let head = [2 | 42 << 16, 1, address, 52, 0, 0, 52 | 32 << 16, 1, 0];
    let entry = [1, 84, address, address, size, size, 7, 4];
    file.extend(
        head.iter()
            .chain(&entry)
            .flat_map(|word: &u32| word.to_le_bytes()),
    );
    file.extend(bytes);
    file
}

/// A number as programs have them, or one of those that need care.
fn number(random: &mut Random) -> u32 {
    match random.below(16) {
        0 => random.next(),
        1 => random.next() & 0x807F_FFFF,
        2 => [0, 1 << 31, 0x7F80_0000, 0xFF80_0000][random.below(4) as usize],
        3 => 0x7F80_0000 | random.next() & 0x807F_FFFF,
        4 => 0x7F00_0000 | random.next() & 0x807F_FFFF,
        5 => 0x0080_0000 | random.next() & 0x80FF_FFFF,
        6 => random.next() & 0xFFFF,
        // Few digits, so that sums and products are exact or lie half way.
        7 => 0x3F80_0000 | random.next() & 0x8070_0000,
        _ => (random.next() & 0x81FF_FFFF) + 0x3F00_0000,
    }
}

/// An instruction that calculates with R0 to R12 or with floating-point registers.
fn instruction(random: &mut Random) -> u16 {
    let (n, m) = (random.below(13) as u16, random.below(13) as u16);
    let (a, b) = (random.below(16) as u16, random.below(16) as u16);
    let byte = random.below(256) as u16;
    let two = |upper: u16, lower: u16| upper << 12 | n << 8 | m << 4 | lower;
    let one = |lower: u16| 0x4000 | n << 8 | lower;
    let real = |lower: u16| 0xF000 | a << 8 | lower;
    match random.below(20) {
        0 | 1 => two(
            3,
            random.pick(&[0, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15]),
        ),
        2 => two(2, random.pick(&[7, 8, 9, 10, 11, 12, 13, 14, 15])),
        3 => two(6, random.pick(&[3, 7, 8, 9, 10, 11, 12, 13, 14, 15])),
        4 => one(random.pick(&[
            0x00, 0x01, 0x04, 0x05, 0x08, 0x09, 0x10, 0x11, 0x15, 0x18, 0x19, 0x20, 0x21, 0x24,
            0x25, 0x28, 0x29,
        ])),
        5 => 0x7000 | n << 8 | byte,
        6 => 0xE000 | n << 8 | byte,
        7 => 0xC800 | random.pick(&[0, 0x100, 0x200, 0x300]) | byte,
        8 => two(4, random.pick(&[12, 13])),
        // T, S and MAC; the beginning of a division.
        9 => random.pick(&[0x0008, 0x0018, 0x0028, 0x0048, 0x0058, 0x0019]),
        // MACH, MACL, FPUL and T as numbers, and one for FPUL.
        10 => random.pick(&[0x000A, 0x001A, 0x005A, 0x0029, 0x405A]) | n << 8,
        // Numbers come from R14 and go to R13.
        11 | 12 => real(0xE9),
        13 => 0xFD0B | b << 4,
        14 | 15 => real(b << 4 | random.pick(&[0, 1, 2, 3, 4, 5, 14])),
        16 => real(random.pick(&[0x0D, 0x1D, 0x2D, 0x3D, 0x4D, 0x5D, 0x6D, 0x7D])),
        // FIPR, FTRV and FSCA.
        17 => random.pick(&[
            0xF0ED | a << 8,
            0xF1FD | (a & 12) << 8,
            0xF0FD | (a & 14) << 8,
        ]),
        // The other bank, and moving pairs.
        18 => random.pick(&[0xFBFD, 0xF3FD]),
        _ => real(random.pick(&[0xAD, 0xBD, 0x8D, 0x9D])),
    }
}

/// A loop over random calculations, with different kinds of rounding and sizes of numbers.
pub fn program(seed: u32) -> Vec<u8> {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9) | 1);
    // MOV.L for R14 and R13, then BRA over the two constants.
    let mut code = vec![0xDE02, 0xDD03, 0xA006, 9, 9, 9];
    for constant in [DATA_AT, RESULTS_AT] {
        code.extend([constant as u16, (constant >> 16) as u16]);
    }
    while code.len() < LENGTH {
        if random.below(40) == 0 {
            // MOV #a,R12; SHLL16 R12; ADD #b,R12; LDS R12,FPSCR.
            let (a, b) = (random.below(32) as u16, random.below(2) as u16);
            code.extend([0xEC00 | a, 0x4C28, 0x7C00 | b, 0x4C6A]);
        }
        code.push(instruction(&mut random));
    }
    // BRA back to the start.
    let distance = (code.len() as u16 + 2).wrapping_neg();
    code.extend([0xA000 | distance & 0xFFF, 9]);
    let mut bytes: Vec<u8> = code.iter().flat_map(|op| op.to_le_bytes()).collect();
    bytes.resize((DATA_AT - CODE_AT) as usize, 0);
    for _ in 0..0x2000 {
        bytes.extend(number(&mut random).to_le_bytes());
    }
    elf(CODE_AT, &bytes)
}

/// A number for everything in a state.
pub fn hash(bytes: &[u8]) -> u64 {
    bytes.chunks(8).fold(0xCBF2_9CE4_8422_2325, |hash, chunk| {
        let mut word = [0; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        (hash ^ u64::from_le_bytes(word))
            .wrapping_mul(0x100_0000_01B3)
            .rotate_left(23)
    })
}

pub fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(
        console.save_state(&mut state),
        "there is room for the state"
    );
    state
}

/// Programs, then pictures, then sounds.
pub const PROGRAMS: u32 = 12;
const PICTURES: u32 = 12;
pub const RESULTS: u32 = 30;

/// The state after a frame with a random program, after a random picture, or after a frame
/// with random sounds, together with what is heard.
pub fn result(seed: u32) -> u64 {
    let Ok(mut console) = Console::with_program(program(seed)) else {
        return 0;
    };
    if seed < PROGRAMS {
        let nothing = Outputs {
            video: false,
            audio: false,
        };
        console.step(&Input::NONE, nothing);
    } else {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9) | 1);
        if seed < PROGRAMS + PICTURES {
            draw(&mut console, &mut random);
        } else {
            make_noise(&mut console, &mut random);
        }
    }
    let heard = console.audio.iter().fold(0, |hash: u64, sample| {
        (hash ^ *sample as u64)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(23)
    });
    hash(&state(&mut console)) ^ heard
}

/// Channels of all kinds, and effects without sense.
fn make_noise(console: &mut Console, random: &mut Random) {
    let now = console.clock;
    let aica = &mut console.bus.aica;
    for at in (0..0x4_0000).step_by(4) {
        aica.write_memory(at, 4, random.next(), now);
    }
    for at in (0x3000..0x3C00).step_by(4) {
        aica.write(at, 4, random.next() >> 8, now);
    }
    for at in (0x2000..0x2040).step_by(4) {
        aica.write(at, 4, random.next() >> 8 & 0xF1F, now);
    }
    aica.write(0x2804, 4, random.below(4) << 13 | 0x40, now);
    aica.write(0x2800, 4, 0xF, now);
    for at in (0..0x2000).step_by(4) {
        let value = match at & 0x7F {
            0 => random.next() >> 8 & 0x4781,
            12 => random.next() >> 8 & 0x3FFF,
            _ => random.next() >> 8,
        };
        aica.write(at, 4, value, now);
    }
    aica.write(0, 4, 0xC200, now);
    let all = Outputs {
        video: false,
        audio: true,
    };
    console.step(&Input::NONE, all);
}

/// Gives the graphics chip triangles, sprites and volumes of all kinds, also such that no
/// program would send, and lets it draw them over and over what is in its memory.
fn draw(console: &mut Console, random: &mut Random) {
    const WIDE: u32 = 20;
    const HIGH: u32 = 15;
    const REGIONS: u32 = 0x10_0000;
    const LISTS: u32 = 0x18_0000;
    let bus = &mut console.bus;
    // Textures, palettes and the fog table.
    for at in (0..0x80_0000).step_by(4) {
        let color = random.next();
        bus.pvr.vram.write32(at, color);
    }
    for offset in (0x200..0x400).chain(0x1000..0x2000).step_by(4) {
        bus.write_pvr(offset, random.next());
    }
    // A picture of 640x480 dots with 16 bits. Every list has blocks of 32 words.
    for (offset, value) in [
        (0x20, 0),
        (0x2C, REGIONS),
        (0x48, random.below(8)),
        (0x4C, 160),
        (0x60, 0x30_0000),
        (0x68, 639 << 16),
        (0x6C, 479 << 16),
        (0x74, random.below(512)),
        (0x7C, 1 << 21),
        (0x88, 0x3A00_0000),
        (0xB0, random.next()),
        (0xB4, random.next()),
        (0xB8, 0x8003 + (random.below(6) << 8)),
        (0xF4, [0x400, 0x401, 0x800][random.below(3) as usize]),
        (0x108, random.below(4)),
        (0x11C, random.below(256)),
        (0x124, LISTS),
        (0x128, 0),
        (0x12C, 0x30_0000),
        (0x130, REGIONS),
        (0x13C, (HIGH - 1) << 16 | (WIDE - 1)),
        (0x140, 0x3_3333),
        (0x164, LISTS + 5 * WIDE * HIGH * 128),
        (0x144, 1 << 31),
    ] {
        bus.write_pvr(offset, value);
    }
    for tile in 0..WIDE * HIGH {
        let last = u32::from(tile == WIDE * HIGH - 1) << 31;
        let sorts = random.below(2) << 29;
        let at = 1 << 24 | (REGIONS + tile * 24);
        let place = (tile / WIDE) << 8 | (tile % WIDE) << 2;
        bus.pvr.vram.write32(at, last | sorts | place);
        for list in 0..5 {
            let start = LISTS + (list * WIDE * HIGH + tile) * 128;
            bus.pvr.vram.write32(at + 4 + list * 4, start);
        }
    }
    for list in 0..5 {
        for _ in 0..40 {
            for block in piece(random, list) {
                bus.pvr.tiles.push(block);
            }
        }
        bus.pvr.tiles.push([0; 8]);
    }
    bus.write_pvr(0x14, 1);
}

/// A head and some corners.
fn piece(random: &mut Random, list: u32) -> Vec<[u32; 8]> {
    let is_volume = list == 1 || list == 3;
    let is_sprite = !is_volume && random.below(3) == 0;
    // Shadow bits: usually both or none, as programs have to send them.
    let shadow = [0, 0xC0, 0x80, random.below(4) << 6][random.below(4) as usize];
    let control = 0x8080_0000 | list << 24 | random.below(4) << 18 | shadow | random.below(64);
    let control = if is_sprite {
        control & !0x70 | 0x2000_0001
    } else {
        control
    };
    let color = |random: &mut Random| match random.below(4) {
        0 => number(random),
        _ => (random.below(300) as f32 / 256.0).to_bits(),
    };
    // Volumes have to be complete now and then.
    let first = if is_volume {
        random.below(3) << 29
    } else {
        random.next()
    };
    let mut head = [control, first, random.next(), random.next(), 0, 0, 0, 0];
    for part in &mut head[4..] {
        *part = color(random);
    }
    let mut blocks = vec![head];
    if !is_volume
        && !is_sprite
        && control >> 4 & 3 == 2
        && (control & 0xC == 0xC || control & 0x40 != 0)
    {
        blocks.push(std::array::from_fn(|_| color(random)));
    }
    let is_long = is_sprite
        || is_volume
        || (control >> 4 & 3 == 1 || control & 0x40 != 0) && control & 8 != 0;
    let (x, y) = (random.below(640) as f32, random.below(480) as f32);
    let near = |random: &mut Random, middle: f32| match random.below(40) {
        0 => number(random),
        1 => middle.to_bits(),
        _ => (middle + random.below(4000) as f32 / 16.0 - 125.0).to_bits(),
    };
    for i in 0..3 + random.below(4) {
        let end = u32::from(i > 1 && random.below(3) == 0) << 28;
        let mut words: Vec<u32> = (0..16).map(|_| color(random)).collect();
        words[0] = 7 << 29 | end;
        let corners: &[usize] = if is_sprite || is_volume {
            &[1, 4, 7, 10]
        } else {
            &[1]
        };
        for &at in corners {
            words[at] = near(random, x);
            words[at + 1] = near(random, y);
            if random.below(16) != 0 {
                words[at + 2] = (1.0 / (1 + random.below(900)) as f32).to_bits();
            }
        }
        blocks.push(std::array::from_fn(|i| words[i]));
        if is_long {
            blocks.push(std::array::from_fn(|i| words[8 + i]));
        }
    }
    blocks
}

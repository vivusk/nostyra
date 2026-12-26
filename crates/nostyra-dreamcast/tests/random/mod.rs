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

/// The state after a frame with a random program.
pub fn result(seed: u32) -> u64 {
    let Ok(mut console) = Console::with_program(program(seed)) else {
        return 0;
    };
    let nothing = Outputs {
        video: false,
        audio: false,
    };
    console.step(&Input::NONE, nothing);
    hash(&state(&mut console))
}

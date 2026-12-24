//! Random programs, and what tests need around them.

use std::sync::atomic::{AtomicU64, Ordering};

use nostyra_core_kit::SavedState;

use crate::console::Console;

pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(0x5851_F42D_4C95_7F2D)
            .wrapping_add(0x1405_7B7E_F767_814F);
        (self.0 >> 32) as u32
    }

    pub fn below(&mut self, end: u32) -> u32 {
        ((u64::from(self.next()) * u64::from(end)) >> 32) as u32
    }
}

/// Runs a test with several seeds, a few at a time. `PSX_TEST_SEEDS` asks for more than
/// the usual number.
pub fn for_each_seed(test: impl Fn(u64) + Sync) {
    let count = std::env::var("PSX_TEST_SEEDS").map_or(24, |n| n.parse().unwrap_or(24));
    let next = AtomicU64::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let seed = next.fetch_add(1, Ordering::Relaxed);
                if seed >= count {
                    break;
                }
                test(seed);
            });
        }
    });
}

pub fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

const CODE: u32 = 0x8001_0000;
const CODE_WORDS: u32 = 0x1000;

/// Where registers of random programs point to.
const PLACES: [u32; 16] = [
    CODE,
    CODE + 0x800,
    0x8002_0000,
    0x8002_0100,
    0xA002_0000,
    0x0002_0200,
    0x1F80_0000,
    0x1F80_0200,
    0x1F80_1070,
    0x1F80_1080,
    0x1F80_10A0,
    0x1F80_10E0,
    0x1F80_1100,
    0x1F80_1110,
    0x1F80_1810,
    0x9FC0_0000,
];

fn opcode(random: &mut Random) -> u32 {
    let mut registers = random.next() & 0x03FF_F800;
    // Few registers, so that instructions depend on each other.
    if random.below(4) != 0 {
        registers &= 0x00E7_3800;
    }
    let near = (random.below(48) as i32 - 16) as u32 & 0xFFFF;
    let offset = random.below(0x20) * [1, 2, 4, 4][random.below(4) as usize];
    // Through registers that nothing writes to: they keep pointing somewhere useful.
    let base = 8 + random.below(16);
    match random.below(40) {
        0..8 => {
            let functions = [
                0, 2, 3, 4, 6, 7, 32, 33, 34, 35, 36, 37, 38, 39, 42, 43, 16, 17, 18, 19, 24, 25,
                26, 27,
            ];
            let function = functions[random.below(functions.len() as u32) as usize];
            registers | random.next() & 0x7C0 | function
        }
        8..14 => (8 + random.below(8)) << 26 | registers | random.next() & 0xFFFF,
        14..18 => (4 + random.below(4)) << 26 | registers | near,
        18 => {
            1 << 26
                | registers & 0x03E0_0000
                | [0, 1, 16, 17][random.below(4) as usize] << 16
                | near
        }
        19 => (2 + random.below(2)) << 26 | ((CODE >> 2 & 0x3FF_FFFF) + random.below(CODE_WORDS)),
        20 => (24 + random.below(2)) << 21 | (random.below(2) * 0xF800) | (8 + random.below(2)),
        21..29 => {
            let load = [0x20, 0x21, 0x22, 0x23, 0x23, 0x24, 0x25, 0x26][random.below(8) as usize];
            load << 26 | base << 21 | registers & 0x001F_0000 | offset
        }
        29..34 => {
            let store = [0x28, 0x29, 0x2A, 0x2B, 0x2E][random.below(5) as usize];
            store << 26 | base << 21 | registers & 0x001F_0000 | offset
        }
        34 => 0x4A00_0000 | random.next() & 0x01FF_FFFF,
        35 => {
            0x4800_0000
                | [0, 2, 4, 6][random.below(4) as usize] << 21
                | registers & 0x001F_0000
                | random.next() & 0xF800
        }
        36 => {
            let transfer = [0x32, 0x3A][random.below(2) as usize];
            transfer << 26 | base << 21 | random.next() & 0x001F_0000 | offset & !3
        }
        37 => 0x4000_0000 | registers & 0x001F_0000 | random.next() & 0xF800,
        38 if random.below(4) == 0 => {
            // Status, so that interrupts go on and off; never the bits that stop the cache.
            0x4080_6000 | (24 + random.below(2)) << 16
        }
        38 => 12 + random.below(2),
        _ => random.next(),
    }
}

/// A console that runs opcodes nobody would write.
pub fn noisy_console(seed: u64) -> Console {
    let mut random = Random(seed * 7919 + 13);
    let mut console = Console::new(seed.is_multiple_of(3));
    console.has_own_bios = false;
    for i in 0..CODE_WORDS {
        let opcode = opcode(&mut random);
        console.poke32(CODE + 4 * i, opcode);
    }
    for i in 0..0x100 {
        console.poke32(0x8002_0000 + 4 * i, random.next());
    }
    stir(&mut console, &mut random);
    console
}

/// Such programs soon end up in a small loop or overwrite their handler. This starts them
/// again somewhere else, with timers and a DMA transfer under way.
pub fn stir(console: &mut Console, random: &mut Random) {
    // Skips whatever failed, and stays within the program.
    let handler = [
        0x401A_7000, // mfc0 k0, epc
        0,
        0x275A_0004, // addiu k0, k0, 4
        0x335A_3FFC, // andi k0, k0, 0x3FFC
        0x3C1B_8001, // lui k1, 0x8001
        0x035B_D025, // or k0, k0, k1
        0x0340_0008, // jr k0
        0x4200_0010, // rfe
    ];
    for (i, opcode) in handler.into_iter().enumerate() {
        console.poke32(0x8000_0080 + 4 * i as u32, opcode);
    }
    for (i, place) in PLACES.into_iter().enumerate() {
        console.cpu.r[8 + i] = place;
    }
    console.cpu.r[24] = CODE + 4 * random.below(CODE_WORDS);
    console.cpu.r[25] = CODE + 4 * random.below(CODE_WORDS);
    let now = console.clock;
    console.write_cop0(12, 0x4000_0401);
    for timer in 0..3 {
        let address = 0x1F80_1100 + 0x10 * timer;
        console.write_io(address + 8, random.below(0x3000), 4, now);
        console.write_io(address + 4, random.next() & 0x3FF, 4, now);
    }
    console.write_io(0x1F80_10F0, 0x0888_8888, 4, now);
    draw(console, random);
    // An ordering table, in data that programs read.
    let words = 1 + random.below(0x80);
    console.write_io(0x1F80_10E0, 0x0002_0000 + 4 * words, 4, now);
    console.write_io(0x1F80_10E4, words, 4, now);
    console.write_io(0x1F80_10E8, 0x1100_0002, 4, now);
    console.write_io(0x1F80_1074, random.next() & 0x7F, 4, now);
    console.cpu.in_slot = false;
    console.cpu.pending = Default::default();
    console.cpu.pc = CODE + 4 * random.below(CODE_WORDS);
    console.schedule();
}

/// Changes the video mode and sends commands to the GPU, some of them cut short.
fn draw(console: &mut Console, random: &mut Random) {
    let now = console.clock;
    let controls = [
        0x0800_0000 | random.next() & 0x7F,
        0x0500_0000 | random.next() & 0x7_FFFF,
        0x0700_0000 | (0x10 + random.below(0x20)) | (0x80 + random.below(0x100)) << 10,
        0x0400_0000 | random.below(4),
        0x1000_0000 | random.below(16),
    ];
    console.write_gpu_control(controls[random.below(5) as usize], now);
    console.write_gpu([0xE400_0000 | random.next() & 0x7_FFFF], now);
    for _ in 0..random.below(12) {
        console.write_gpu(gpu_command(random), now);
    }
    if random.below(3) == 0 {
        return;
    }
    // A list in memory that never ends, so that drawing goes on in the next frames.
    const LIST: u32 = 0x4_0000;
    const NODE: u32 = 0x40;
    let nodes = 1 + random.below(40);
    for node in 0..nodes {
        let words = gpu_command(random);
        let at = 0x8000_0000 | (LIST + node * NODE);
        let next = LIST + (node + 1) % nodes * NODE;
        console.poke32(at, (words.len() as u32) << 24 | next);
        for (i, word) in words.into_iter().enumerate() {
            console.poke32(at + 4 + 4 * i as u32, word);
        }
    }
    console.write_gpu_control(0x0400_0002, now);
    console.write_io(0x1F80_10A0, LIST, 4, now);
    console.write_io(0x1F80_10A8, 0x0100_0401, 4, now);
}

fn gpu_command(random: &mut Random) -> Vec<u32> {
    let command = [
        0x02, 0x20, 0x30, 0x40, 0x60, 0x80, 0xA0, 0xC0, 0xE1, 0xE2, 0xE5, 0xE6,
    ][random.below(12) as usize];
    let kind = match command {
        0x20 | 0x30 | 0x40 | 0x60 => random.next() & 0x1F,
        _ => 0,
    };
    let first = (command | kind) << 24 | random.next() & 0xFF_FFFF;
    // Small numbers are coordinates and sizes that make sense.
    let rest = (0..1 + random.below(14)).map(|_| random.next() & 0x00FF_01FF);
    std::iter::once(first).chain(rest).collect()
}

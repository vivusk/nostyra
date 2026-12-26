//! Programs and pictures of random numbers. They come out the same everywhere, so the states
//! that they leave behind tell whether two computers calculate alike. Used by the tests and by
//! the WebAssembly harness.

mod opcodes;

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};
use nostyra_psp_libretro::console::Console;
use nostyra_psp_libretro::ge::List;

pub use opcodes::Random;
use opcodes::{body, DATA_REGISTER};

const PROGRAM_AT: u32 = 0x0880_4000;
/// Behind the description of the module.
const CODE_AT: u32 = PROGRAM_AT + 0x40;
const LENGTH: usize = 3000;
const DATA_AT: u32 = 0x0890_0000;
/// How far programs go through their data.
const DATA: u32 = 0x1_0000;

/// An ELF file with one part, which begins with an empty description of the module.
pub fn elf(code: &[u32]) -> Vec<u8> {
    let size = 0x40 + 4 * code.len() as u32;
    let mut file = b"\x7FELF\x01\x01\x01".to_vec();
    file.resize(16, 0);
    let head = [2 | 8 << 16, 1, CODE_AT, 52, 0, 0, 52 | 32 << 16, 1, 0];
    let entry = [1, 0x100, PROGRAM_AT, 0x100, size, size, 7, 16];
    file.extend(
        head.iter()
            .chain(&entry)
            .flat_map(|word: &u32| word.to_le_bytes()),
    );
    file.resize(0x140, 0);
    file.extend(code.iter().flat_map(|op| op.to_le_bytes()));
    file
}

/// A loop over random calculations. Every round begins with other numbers, and leaves its
/// results behind.
pub fn program(seed: u32) -> Vec<u8> {
    let mut random = Random(u64::from(seed) * 0x9E37_79B9 + 1);
    const PLACE: u32 = 21;
    let immediate = |op: u32, s: u32, t: u32, value: u32| op << 26 | s << 21 | t << 16 | value;
    let mut code = vec![
        // addiu, andi: the next piece of the data. lui, addu: its address.
        immediate(9, PLACE, PLACE, 0x1F0),
        immediate(12, PLACE, PLACE, DATA - 16),
        immediate(15, 0, DATA_REGISTER, DATA_AT >> 16),
        DATA_REGISTER << 21 | PLACE << 16 | DATA_REGISTER << 11 | 0x21,
    ];
    // Loads all registers from an offset, or stores them there.
    let registers = |[word, float, vector]: [u32; 3], offset: u32| {
        let words = (0..14).map(move |i| immediate(word, DATA_REGISTER, i, offset + 4 * i));
        let floats = (0..32).map(move |i| immediate(float, DATA_REGISTER, i, offset + 64 + 4 * i));
        let vectors =
            (0..32).map(move |i| immediate(vector, DATA_REGISTER, i, offset + 192 + 16 * i));
        words.chain(floats).chain(vectors)
    };
    code.extend(registers([0x23, 0x31, 0x36], 0));
    let start = CODE_AT + 4 * code.len() as u32;
    code.extend(body(&mut random, LENGTH, start));
    code.extend(registers([0x2B, 0x39, 0x3E], 0x4000));
    code.extend([2 << 26 | CODE_AT >> 2 & 0x03FF_FFFF, 0]);
    elf(&code)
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

/// Programs, then pictures.
pub const PROGRAMS: u32 = 10;
pub const RESULTS: u32 = 40;

/// The state after two frames with a random program, or after a random picture that some
/// threads have helped to draw.
pub fn result(seed: u32, helpers: usize) -> u64 {
    let Ok(mut console) = Console::with_program(program(seed)) else {
        return 0;
    };
    let mut random = Random(u64::from(seed) * 0x1234_5679 + 77);
    if seed < PROGRAMS {
        let data: Vec<u8> = (0..DATA / 4 + 0x400)
            .flat_map(|_| random.float().to_le_bytes())
            .collect();
        console.write_bytes(DATA_AT, &data);
        for _ in 0..2 {
            let nothing = Outputs {
                video: false,
                audio: false,
            };
            console.step(&Input::NONE, nothing);
        }
    } else {
        console.set_threads(helpers);
        draw(&mut console, &mut random);
    }
    hash(&state(&mut console))
}

const LIST_AT: u32 = 0x08A0_0000;
const VERTICES_AT: u32 = 0x08B0_0000;
const TEXTURES_AT: u32 = 0x08C0_0000;
const VIDEO_AT: u32 = 0x0400_0000;

/// A list for the graphics engine, and its vertices.
struct Lists {
    commands: Vec<u32>,
    vertices: Vec<u8>,
}

impl Lists {
    fn set(&mut self, command: u32, value: u32) {
        self.commands.push(command << 24 | value & 0xFF_FFFF);
    }

    fn set_float(&mut self, command: u32, value: f32) {
        self.set(command, value.to_bits() >> 8);
    }

    /// An address: its upper bits are in another register.
    fn set_address(&mut self, command: u32, address: u32) {
        self.set(0x10, address >> 8 & 0xF_0000);
        self.set(command, address);
    }

    /// A number between -1 and 1 or, for vertices on the screen, `flat`.
    fn number(&mut self, kind: u32, value: f32, flat: Option<f32>) {
        match kind {
            1 => self
                .vertices
                .push((flat.unwrap_or(value * 127.0)) as i32 as u8),
            2 => {
                let value = flat.unwrap_or(value * 32767.0) as i32 as u16;
                self.vertices.extend(value.to_le_bytes());
            }
            _ => self
                .vertices
                .extend(flat.unwrap_or(value).to_bits().to_le_bytes()),
        }
    }

    fn align(&mut self, unit: usize) {
        let size = self.vertices.len().next_multiple_of(unit.max(1));
        self.vertices.resize(size, 0);
    }

    fn vertex(&mut self, random: &mut Random, kind: u32) {
        const UNIT: [usize; 4] = [0, 1, 2, 4];
        let of = |shift: u32| kind >> shift & 3;
        let unit = |shift: u32| UNIT[of(shift) as usize];
        let is_flat = kind >> 23 != 0;
        let color = [0, 0, 0, 0, 2, 2, 2, 4][(kind >> 2 & 7) as usize];
        let units = [unit(9), unit(0), color, unit(5), unit(7)];
        let widest = units.into_iter().max().unwrap_or(1);
        for _ in 0..=(kind >> 18 & 7) {
            self.align(widest);
            for (shift, count) in [(9, (kind >> 14 & 7) + 1), (0, 2), (2, 1), (5, 3), (7, 3)] {
                if shift == 2 {
                    self.align(color);
                    let bytes = random.next().to_le_bytes();
                    self.vertices.extend(&bytes[..color]);
                    continue;
                }
                if of(shift) == 0 {
                    continue;
                }
                self.align(unit(shift));
                for i in 0..count {
                    let limit = match (shift, i) {
                        (7, 0) => 560,
                        (7, 1) => 330,
                        (7, _) => 65536,
                        _ => 256,
                    };
                    let flat = is_flat.then(|| random.below(limit) as f32 - 0.25);
                    let value = random.below(2001) as f32 / 1000.0 - 1.0;
                    self.number(of(shift), value, flat);
                }
            }
            self.align(widest);
        }
    }
}

/// A register that says how to draw, with a number that may have any sense.
fn change(random: &mut Random, lists: &mut Lists) {
    let any = random.next();
    let part = (any >> 8 & 0xFFFF) as f32 / 65536.0;
    let pick = |from: &[u32]| from[(any >> 8) as usize % from.len()];
    match random.below(21) {
        // Lights, culling, texture, fog, dithering, blending, the tests, logic, normals.
        0..=3 => lists.set(
            pick(&[
                0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1E, 0x1E, 0x1F, 0x20, 0x21, 0x21,
                0x22, 0x23, 0x23, 0x24, 0x27, 0x28, 0x50, 0x50, 0x51, 0x5E, 0x9B, 0xE7,
            ]),
            u32::from(random.below(3) > 0),
        ),
        4 => {
            // Colours of the material and of all lights, and of fog, tests and blending.
            let command = pick(&[
                0x54, 0x55, 0x56, 0x57, 0x58, 0x5C, 0x5D, 0x8F, 0x90, 0x91, 0x92, 0x95, 0x98, 0xCA,
                0xCF, 0xD9, 0xE0, 0xE1,
            ]);
            if command >= 0xE0 {
                return lists.set(0xE0 + random.below(2), random.next());
            }
            lists.set(command, random.next());
        }
        5 => lists.set(0x53, any & 7),
        6 => lists.set(0x5F + random.below(4), (any & 3) << 8 | any >> 8 & 3),
        // Where lights are and shine to, how they fade, and spots.
        7 => {
            for i in 0..3 {
                let value = random.below(400) as f32 / 50.0 - 4.0;
                lists.set_float(0x63 + 3 * (any & 7) + i, value);
            }
        }
        8 => lists.set_float(0x7B + any % 12, part),
        9 => lists.set_float(pick(&[0x5B, 0x87, 0x88, 0x89]), part * 40.0),
        10 => lists.set_float(0x8B + (any & 3), part),
        // Textures: place, size, kind, filter, edges, levels and function.
        11 => {
            let address = match random.below(4) {
                0 => VIDEO_AT + (any & 0x1F_FFF0),
                _ => TEXTURES_AT + (any & 0x7_FFF0),
            };
            let level = random.below(3);
            lists.set(0xA0 + level, address);
            lists.set(0xA8 + level, address >> 8 & 0xF_0000 | 8 << random.below(7));
            lists.set(0xB8 + level, random.below(9) << 8 | random.below(9));
        }
        12 => {
            lists.set(0xC2, random.below(3) << 16 | random.below(2));
            lists.set(0xC3, random.below(11));
            lists.set(0xC5, random.below(4) | random.below(9) << 2 | 0xFF00);
            lists.set(0xC4, random.below(33));
        }
        13 => {
            lists.set(0xC6, random.below(2) << 8 | random.below(8));
            lists.set(0xC7, random.below(2) << 8 | random.below(2));
            lists.set(0xC8, (any & 0xFF) << 16 | random.below(3));
            lists.set(0xC9, random.below(5) | (any & 1) << 8 | (any & 2) << 15);
        }
        14 => {
            lists.set(0xC0, random.below(3) | random.below(4) << 8);
            lists.set_float(0x48 + (any & 3), part * 3.0);
        }
        15 => {
            lists.set_float(0xCD, part * 4.0);
            lists.set_float(0xCE, part);
        }
        // The tests, and what happens to the stencil.
        16 => {
            let how = pick(&[0xDB, 0xDC, 0xDE, 0xD8]);
            lists.set(how, random.next() & 0xFF_FF00 | (1 + random.below(7)));
            lists.set(0xDD, random.next() & 0x07_0707);
        }
        17 => lists.set(
            0xDF,
            random.below(6) << 8 | random.below(11) << 4 | random.below(11),
        ),
        18 => {
            lists.set(0xE2 + (any & 3), random.next());
            lists.set(0xE6, random.below(16));
        }
        // Depths that are drawn, how far a texture slopes, and the parts of curves.
        19 => {
            lists.set(0xD6, random.below(3) / 2 * (any & 0x7FFF));
            lists.set(0xD7, 0xFFFF - random.below(3) / 2 * (any >> 8 & 0x7FFF));
            lists.set_float(0xD0, part * 8.0);
            lists.set(0x36, random.below(9) << 8 | random.below(9));
            lists.set(0x37, any & 3);
            lists.set(0x38, any >> 2 & 1);
        }
        _ => {
            let is_rare = random.below(4) == 0;
            lists.set(0xD3, u32::from(is_rare) * (1 | random.next() & 0x700));
            lists.set(0xE8, u32::from(is_rare) * random.next());
            lists.set(0xE9, u32::from(is_rare) * (any & 0xFF));
        }
    }
}

/// What every list needs: places for the picture and depths, the window and the matrices.
fn set_up(random: &mut Random, lists: &mut Lists) {
    for (command, value) in [
        (0x9C, 0),
        (0x9D, 4 << 16 | 512),
        (0xD2, random.below(4)),
        (0x9E, 0x11_0000),
        (0x9F, 4 << 16 | 512),
        (0x16, 271 << 10 | 479),
        (0xD4, random.below(40) << 10 | random.below(90)),
        (
            0xD5,
            ((271 - random.below(40)) << 10) | (479 - random.below(90)),
        ),
        (0xD6, 0),
        (0xD7, 0xFFFF),
        (0x4C, (2048 - 240) << 4),
        (0x4D, (2048 - 136) << 4),
        (0xB0, TEXTURES_AT),
        (0xB1, TEXTURES_AT >> 8),
        (0xDE, 7),
        (0x36, 4 << 8 | 4),
    ] {
        lists.set(command, value);
    }
    let window = [240.0, -136.0, 32767.5, 2048.0, 2048.0, 32767.5];
    for (command, value) in (0x42..).zip(window) {
        lists.set_float(command, value);
    }
    for scale in [0x48, 0x49] {
        lists.set_float(scale, 1.0);
    }
    // Weights for morphing.
    for command in 0x2C..0x34 {
        lists.set_float(command, random.below(100) as f32 / 100.0);
    }
    // Bones, the world, the view and the texture: three by three numbers, and a place.
    for (number, count) in [(0x2A, 8), (0x3A, 1), (0x3C, 1), (0x40, 1)] {
        lists.set(number, 0);
        for i in 0..count * 12 {
            let mut value = random.below(200) as f32 / 100.0 - 1.0;
            if i % 4 == 0 && i % 12 < 9 {
                value += 1.0;
            }
            if number == 0x3C && i == 11 {
                value -= 3.0;
            }
            lists.set_float(number + 1, value);
        }
    }
    lists.set(0x3E, 0);
    let projection = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.76, 0.0, 0.0],
        [0.0, 0.0, -1.01, -1.0],
        [0.0, 0.0, -1.01, 0.0],
    ];
    for value in projection.as_flattened() {
        lists.set_float(0x3F, *value);
    }
}

/// Lets the graphics engine draw things of all kinds, also such that no program would send,
/// over what is in its memory.
fn draw(console: &mut Console, random: &mut Random) {
    let mut noise = |size: u32| -> Vec<u8> {
        let words = (0..size / 4).flat_map(|_| random.next().to_le_bytes());
        words.collect()
    };
    let (video, textures) = (noise(0x20_0000), noise(0x10_0000));
    console.write_bytes(VIDEO_AT, &video);
    console.write_bytes(TEXTURES_AT, &textures);
    let mut lists = Lists {
        commands: Vec::new(),
        vertices: Vec::new(),
    };
    set_up(random, &mut lists);
    for _ in 0..150 {
        for _ in 0..random.below(12) {
            change(random, &mut lists);
        }
        let is_flat = random.below(3) == 0;
        let mut kind = random.below(4)
            | [0, 4, 5, 6, 7][random.below(5) as usize] << 2
            | random.below(4) << 5
            | (1 + random.below(3)) << 7;
        if is_flat {
            // Bytes do not reach far enough.
            kind = kind & !0x180 | (2 + random.below(2)) << 7 | 1 << 23;
        } else {
            kind |= random.below(4) << 9 | random.below(8) << 14;
            if random.below(6) == 0 {
                kind |= random.below(8) << 18;
            }
        }
        // Curves have rows of points.
        let is_curve = random.below(8) == 0;
        let (wide, high) = (4 + random.below(5), 4 + random.below(5));
        let count = match is_curve {
            true => wide * high,
            false => 2 + random.below(20),
        };
        lists.align(4);
        let place = lists.vertices.len() as u32;
        for _ in 0..count {
            lists.vertex(random, kind);
        }
        let index = random.below(3);
        let indices = lists.vertices.len().next_multiple_of(4) as u32;
        if index > 0 {
            lists.align(4);
            for _ in 0..count {
                let bytes = random.below(count).to_le_bytes();
                lists.vertices.extend(&bytes[..index as usize]);
            }
            lists.set_address(2, VERTICES_AT + indices);
        }
        lists.set(0x12, kind | index << 11);
        lists.set_address(1, VERTICES_AT + place);
        if is_curve {
            let ends = random.below(16) << 16;
            lists.set(5 + random.below(2), ends | high << 8 | wide);
        } else {
            lists.set(4, random.below(7) << 16 | count);
        }
        if random.below(20) == 0 {
            // Copies a block, perhaps over a texture.
            let to = [TEXTURES_AT, VIDEO_AT][random.below(2) as usize];
            for (command, value) in [
                (0xB2, VIDEO_AT),
                (0xB3, 4 << 16 | 512),
                (0xB4, to + 0x1_0000),
                (0xB5, to >> 8 & 0xFF_0000 | 256),
                (0xEB, random.below(100) << 10 | random.below(200)),
                (0xEC, random.below(100) << 10 | random.below(50)),
                (0xEE, random.below(60) << 10 | random.below(90)),
                (0xEA, random.below(2)),
            ] {
                lists.set(command, value);
            }
        }
    }
    lists.set(0x0F, 0);
    lists.set(0x0C, 0);
    let commands: Vec<u8> = lists
        .commands
        .iter()
        .flat_map(|c| c.to_le_bytes())
        .collect();
    console.write_bytes(LIST_AT, &commands);
    console.write_bytes(VERTICES_AT, &lists.vertices);
    let mut list = List {
        at: LIST_AT,
        ..List::default()
    };
    console.bus.ge.run(&mut console.memory.parts(), &mut list);
    console.bus.ge.end_pass();
}

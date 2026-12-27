//! What the second vector unit and the graphics chip get: a list for the DMA controller
//! that sends the unit's program, its constants and all strips.

pub const LIST: u32 = 0x80_0000;
const CORNERS: u32 = 48;
const NOP: u32 = 0x2FF;
const IDLE: u32 = 0x8000_033C;

const fn number(n: u32) -> u32 {
    if n < 60 {
        n
    } else {
        60 | n & 3 | ((n - 64) >> 2) << 6
    }
}

/// An upper instruction: fields, registers t, s, d, number.
const fn up(fields: u32, t: u32, s: u32, d: u32, n: u32) -> u32 {
    fields << 21 | t << 16 | s << 11 | d << 6 | number(n)
}

/// A lower one of the large group, and one with a distance.
const fn low(fields: u32, t: u32, s: u32, n: u32) -> u32 {
    0x40 << 25 | fields << 21 | t << 16 | s << 11 | number(n)
}
const fn far(kind: u32, fields: u32, t: u32, s: u32, distance: i32) -> u32 {
    kind << 25 | fields << 21 | t << 16 | s << 11 | distance as u32 & 0x7FF
}
const fn add_long(t: u32, s: u32, value: u32) -> u32 {
    8 << 25 | (value >> 11) << 21 | t << 16 | s << 11 | value & 0x7FF
}

/// Registers 1 to 4 are the matrix, 5 to 7 where the lights are, 8 to 11 their colours,
/// 12 and 13 the size and place of the picture.
fn unit_program() -> Vec<[u32; 2]> {
    let mut code = Vec::new();
    code.push([NOP, low(0, 1, 0, 168)]); // xtop
    for register in 1..14 {
        code.push([NOP, far(0, 15, register, 0, register as i32 - 1)]);
    }
    code.push([NOP, add_long(4, 0, CORNERS)]);
    code.push([NOP, add_long(2, 1, 1)]);
    code.push([NOP, add_long(5, 1, 1 + CORNERS * 3)]);
    code.push([NOP, add_long(6, 5, 0)]);
    code.push([NOP, far(0, 15, 20, 1, 0)]);
    code.push([NOP, low(15, 5, 20, 117)]);
    let start = code.len() as i32;
    code.extend([
        [NOP, low(15, 16, 2, 116)],
        [NOP, low(15, 15, 2, 116)],
        [NOP, low(15, 14, 2, 116)],
        [up(15, 15, 5, 0, 88), 9 << 25 | 4 << 16 | 4 << 11 | 1],
        [up(15, 15, 6, 0, 73), IDLE],
        [up(15, 15, 7, 18, 10), IDLE],
        [up(15, 14, 1, 0, 88), IDLE],
        [up(15, 14, 2, 0, 73), IDLE],
        [up(15, 14, 3, 0, 74), IDLE],
        [up(15, 0, 4, 17, 11), IDLE],
        [up(15, 0, 18, 18, 16), IDLE],
        [up(15, 18, 8, 0, 88), IDLE],
        [up(15, 18, 9, 0, 73), IDLE],
        [
            up(15, 18, 10, 0, 74),
            low(3 | 3 << 2, 17, 0, 120), // 1 / w
        ],
        [up(15, 0, 11, 19, 11), IDLE],
        [up(14, 17, 17, 0, 95), IDLE],
        [up(14, 0, 13, 0, 91), low(0, 0, 0, 123)],
        [up(14, 0, 17, 17, 28), IDLE],
        [up(14, 0, 16, 16, 28), IDLE],
        [up(14, 12, 17, 17, 41), 0x12 << 25 | 0x3FFFF],
        [up(15, 19, 19, 0, 84), add_long(1, 1, 0x7FFF)],
        [NOP, low(15, 5, 16, 117)],
        [up(14, 17, 17, 0, 85), low(15, 5, 19, 117)],
        [NOP, low(14, 5, 17, 117)],
    ]);
    let here = code.len() as i32;
    code.push([NOP, far(0x2D, 0, 0, 4, start - here - 1)]);
    code.push([NOP, far(5, 1, 1, 5, -1)]);
    code.push([NOP | 1 << 30, low(0, 0, 6, 172)]);
    code.push([NOP, IDLE]);
    code
}

/// The words of the list; everything goes to the second VIF as it is.
#[derive(Default)]
struct Words(Vec<u32>);

impl Words {
    fn fill(&mut self) {
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
    }

    /// Vectors into the unit's data memory; with `turn` from the buffer's start.
    fn unpack(&mut self, at: u32, turn: bool, vectors: &[[u32; 4]]) {
        for part in vectors.chunks(128).enumerate() {
            self.fill();
            let at = at + part.0 as u32 * 128;
            let count = part.1.len() as u32 & 255;
            self.0.extend([
                0x0100_0101,
                0,
                0,
                0x6C00_0000 | count << 16 | u32::from(turn) << 15 | at,
            ]);
            self.0.extend(part.1.iter().flatten());
        }
    }

    /// A packet straight to the graphics chip.
    fn direct(&mut self, vectors: &[[u32; 4]]) {
        self.fill();
        self.0
            .extend([0, 0, 0x1100_0000, 0x5000_0000 | vectors.len() as u32]);
        self.0.extend(vectors.iter().flatten());
    }
}

fn numbers(v: [f32; 4]) -> [u32; 4] {
    v.map(f32::to_bits)
}

/// Settings of the graphics chip's registers as a packet.
fn settings(list: &[(u32, u64)]) -> Vec<[u32; 4]> {
    let mut packet = vec![[list.len() as u32 | 0x8000, 1 << 28, 0xE, 0]];
    for &(register, value) in list {
        packet.push([value as u32, (value >> 32) as u32, register, 0]);
    }
    packet
}

const TEXTURES: u32 = 8;

fn texture_base(i: u32) -> u64 {
    u64::from(0x2300 + i * 0x100)
}
const COLOURS: u64 = 0x3000;

/// A picture of 256 by 256 with 256 colours.
fn upload(i: u32) -> Vec<[u32; 4]> {
    let mut packet = settings(&[
        (0x50, texture_base(i) << 32 | 4 << 48 | 0x13 << 56),
        (0x51, 0),
        (0x52, 256 | 256 << 32),
        (0x53, 0),
    ]);
    packet[0][0] &= !0x8000;
    packet.push([4096 | 0x8000, 2 << 26, 0, 0]);
    let texel = |x: u32, y: u32| {
        let wave = ((x * (3 + i)) ^ (y * (5 + i))) & 63;
        (wave + (x / 32 + y / 32) % 4 * 64) & 255
    };
    for y in 0..256 {
        for x in (0..256).step_by(16) {
            packet.push(std::array::from_fn(|word| {
                (0..4).fold(0, |all, byte| {
                    all | texel(x + word as u32 * 4 + byte, y) << (byte * 8)
                })
            }));
        }
    }
    packet
}

fn colours() -> Vec<[u32; 4]> {
    let mut packet = settings(&[
        (0x50, COLOURS << 32 | 1 << 48),
        (0x51, 0),
        (0x52, 16 | 16 << 32),
        (0x53, 0),
    ]);
    packet[0][0] &= !0x8000;
    packet.push([64 | 0x8000, 2 << 26, 0, 0]);
    for at in (0..256u32).step_by(4) {
        packet.push(std::array::from_fn(|i| {
            let c = at + i as u32;
            0x8000_0000 | ((c * 3) & 255) << 16 | ((c * 7) & 255) << 8 | (255 - c)
        }));
    }
    packet
}

/// The list, for the place in memory above. `layers` are see-through sheets over all of
/// the picture.
pub fn build(triangles: u32, layers: u32) -> Vec<u32> {
    let mut words = Words::default();
    // BASE 32, OFFSET 400
    words.0.extend([0x0300_0020, 0x0200_0190, 0, 0]);
    let code = unit_program();
    let mut program: Vec<u32> = code.iter().flat_map(|[up, low]| [*low, *up]).collect();
    program.resize(program.len().next_multiple_of(4), 0);
    words.0.extend([
        0,
        0,
        0x1100_0000,
        0x4A00_0000 | (program.len() as u32 / 2) << 16,
    ]);
    words.0.extend(program);
    words.unpack(
        0,
        false,
        &[
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.6, 0.0, -0.4, 0.0],
            [0.6, 0.8, 0.1, 0.0],
            [0.5, -0.6, 0.9, 0.0],
            [90.0, 60.0, 40.0, 0.0],
            [20.0, 60.0, 30.0, 0.0],
            [20.0, 40.0, 90.0, 0.0],
            [50.0, 50.0, 60.0, 90.0],
            [320.0, 224.0, 100000.0, 0.0],
            [2048.0, 2048.0, 0.0, 0.0],
        ]
        .map(numbers),
    );
    // Pictures that change every field, as a film or a font would.
    words.direct(&upload(0));
    words.direct(&colours());
    for i in 1..TEXTURES {
        words.direct(&upload(i));
    }
    let clear = [
        // An empty picture: a sprite over all of it.
        (0x47, 0x30000),
        (0x00, 6),
        (0x01, 0x8020_1008),
        (0x05, ((2048 - 320) * 16) | (((2048 - 224) * 16) << 16)),
        (0x05, ((2048 + 320) * 16) | (((2048 + 224) * 16) << 16)),
        (0x47, 0x50000),
    ];
    let mut set = vec![
        (0x4C, 10 << 16),
        (0x4E, 0x8C | 1 << 24),
        (0x18, ((2048 - 320) * 16) | (((2048 - 224) * 16) << 32)),
        (0x40, 639 << 16 | 447 << 48),
        (0x1A, 1),
        (0x46, 1),
        (0x42, 0x44),
        (0x14, 0x60),
        (0x08, 0),
    ];
    set.extend(clear);
    words.direct(&settings(&set));

    let mut seed = 12345u32;
    let mut random = move |low: f32, high: f32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        low + (seed >> 8) as f32 / (1 << 24) as f32 * (high - low)
    };
    let strips = triangles / (CORNERS - 2);
    let mut last = u32::MAX;
    for strip in 0..strips {
        // As games do it: sorted by texture.
        let texture = strip * TEXTURES * 4 / strips;
        if texture != last {
            last = texture;
            let tex0 = texture_base(texture % TEXTURES)
                | 4 << 14
                | 0x13 << 20
                | 8 << 26
                | 8 << 30
                | COLOURS << 37
                | 1 << 61;
            words.direct(&settings(&[(0x06, tex0)]));
        }
        let clear = strip % 4 == 3;
        let prim = 4 | 1 << 3 | 1 << 4 | u32::from(clear) << 6;
        let mut batch = vec![[CORNERS | 0x8000, 1 << 14 | prim << 15 | 3 << 28, 0x512, 0]];
        let (x, y, z) = (random(-2.2, 2.0), random(-2.2, 2.2), random(2.0, 6.0));
        let bend = random(-0.03, 0.03);
        let mut turn = random(0.0, std::f32::consts::TAU);
        let (mut x, mut y) = (x, y);
        for i in 0..CORNERS {
            let side = if i % 2 == 0 { -0.03 } else { 0.03 };
            if i % 2 == 0 {
                turn += bend * 3.0;
                x += turn.cos() * 0.045;
                y += turn.sin() * 0.045;
            }
            let (nx, ny) = (-turn.sin(), turn.cos());
            batch.push(numbers([i as f32 / 24.0, side * 4.0 + 0.5, 1.0, 0.0]));
            batch.push(numbers([nx * side * 20.0, ny * side * 20.0, 0.7, 0.0]));
            batch.push(numbers([x + nx * side, y + ny * side, z, 1.0]));
        }
        words.unpack(0, true, &batch);
        words.0.extend([0x1400_0000, 0, 0, 0]);
    }
    words.fill();

    for layer in 0..layers {
        // Every other one from a texture, each at another place.
        let textured = layer % 2;
        let tex0 = texture_base(layer % TEXTURES) | 4 << 14 | 0x13 << 20 | 8 << 26 | 8 << 30;
        let shift = u64::from(layer * 40);
        words.direct(&settings(&[
            (0x06, tex0 | COLOURS << 37 | 1 << 61),
            (0x47, 0x30000),
            (0x00, u64::from(6 | textured << 4 | 1 << 6 | 1 << 8)),
            (0x01, 0x1080_7060 + u64::from(layer * 0x50301)),
            (0x03, shift | shift << 16),
            (0x05, ((2048 - 320) * 16) | (((2048 - 224) * 16) << 16)),
            (0x03, (shift + 4000) | (shift + 3000) << 16),
            (0x05, ((2048 + 320) * 16) | (((2048 + 224) * 16) << 16)),
            (0x47, 0x50000),
        ]));
    }
    words.fill();

    // One link of the list for every piece.
    let mut list = Vec::new();
    let pieces = words.0.chunks(60_000);
    let count = pieces.len();
    for (i, piece) in pieces.enumerate() {
        let kind = if i + 1 == count { 7 } else { 1 };
        list.extend([(piece.len() as u32 / 4) | (kind << 28), 0, 0, 0]);
        list.extend(piece);
    }
    list
}

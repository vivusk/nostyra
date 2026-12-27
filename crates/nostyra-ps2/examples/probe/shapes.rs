//! Shapes in rows of eight, each in a square of 64 pixels: without a texture, with one,
//! filtered and not, see-through, sprites of several sizes, lines.

use super::{Order, Probe};

const LIST: u32 = 0x60_0000;
/// The DMA channel to the graphics chip.
const TO_CHIP: u32 = 0x1000_A000;
const TEXTURE: u64 = 0x2300;

fn quad(value: u64, register: u32) -> [u32; 4] {
    [value as u32, (value >> 32) as u32, register, 0]
}

fn tag(count: usize, kind: u32) -> [u32; 4] {
    match kind {
        // Registers with their addresses.
        0 => [count as u32 | 0x8000, 1 << 28, 0xE, 0],
        // A picture.
        _ => [count as u32 | 0x8000, 2 << 26, 0, 0],
    }
}

struct Random(u32);

impl Random {
    fn below(&mut self, end: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((u64::from(self.0) * u64::from(end)) >> 32) as u32
    }
}

mod prim {
    pub const LINE: u64 = 1;
    pub const TRIANGLE: u64 = 3;
    pub const SPRITE: u64 = 6;
    pub const SMOOTH: u64 = 1 << 3;
    pub const TEXTURED: u64 = 1 << 4;
    pub const BLENDS: u64 = 1 << 6;
    pub const BY_TEXEL: u64 = 1 << 8;
}

/// What the rows are drawn with: attributes, filter, function of the texture.
const ROWS: [(u64, u64, u64); 7] = [
    (prim::TRIANGLE, 0, 1),
    (prim::TRIANGLE | prim::SMOOTH, 0, 1),
    (prim::TRIANGLE | prim::TEXTURED, 0, 1),
    (prim::TRIANGLE | prim::TEXTURED, 0x60, 1),
    (
        prim::TRIANGLE | prim::TEXTURED | prim::SMOOTH | prim::BLENDS,
        0x60,
        0,
    ),
    (prim::SPRITE | prim::TEXTURED | prim::BY_TEXEL, 0, 1),
    (prim::LINE | prim::SMOOTH, 0, 1),
];

pub fn add(probe: &mut Probe) {
    let mut random = Random(4711);
    let mut words = Vec::new();
    // A texture of 16 by 16 pixels.
    let mut set = vec![
        quad(TEXTURE << 32 | 1 << 48, 0x50),
        quad(0, 0x51),
        quad(16 | 16 << 32, 0x52),
        quad(0, 0x53),
    ];
    words.push(tag(set.len(), 0));
    words[0][0] &= !0x8000;
    words.append(&mut set);
    words.push(tag(64, 1));
    for _ in 0..64 {
        words.push(std::array::from_fn(|_| {
            random.below(1 << 24) | 0x4000_0000 << random.below(2)
        }));
    }
    let mut set = vec![
        quad(10 << 16, 0x4C),
        quad(0x8C | 1 << 32, 0x4E),
        quad(0, 0x18),
        quad(639 << 16 | 447 << 48, 0x40),
        quad(1, 0x1A),
        quad(1, 0x46),
        quad(0x44, 0x42),
        quad(0, 0x08),
        quad(0x30000, 0x47),
        // An empty picture.
        quad(prim::SPRITE, 0x00),
        quad(0x8040_2010, 0x01),
        quad(0, 0x05),
        quad(640 << 4 | 448 << 20, 0x05),
    ];
    for (row, (attributes, filter, function)) in ROWS.into_iter().enumerate() {
        set.push(quad(filter, 0x14));
        set.push(quad(
            TEXTURE | 1 << 14 | 4 << 26 | 4 << 30 | 1 << 34 | function << 35,
            0x06,
        ));
        set.push(quad(attributes, 0x00));
        for column in 0..10u32 {
            let corners = if attributes & 7 == prim::TRIANGLE {
                3
            } else {
                2
            };
            for corner in 0..corners {
                let (x, y) = if attributes & 7 == prim::SPRITE {
                    // One to one, then larger and smaller, and off the grid.
                    let size = [256, 512, 384, 200, 768, 256, 512, 301, 900, 128][column as usize];
                    let off = [0, 0, 0, 0, 0, 8, 8, 5, 3, 1][column as usize];
                    (off + corner * size, off + corner * size)
                } else {
                    (random.below(63 * 16), random.below(63 * 16))
                };
                let (x, y) = (column * 1024 + x, row as u32 * 1024 + y);
                let q = 0.5 + random.below(1024) as f32 / 1024.0;
                let colour = random.below(1 << 24) | (0x40 + random.below(64)) << 24;
                set.push(quad(u64::from(colour) | u64::from(q.to_bits()) << 32, 0x01));
                if attributes & prim::BY_TEXEL != 0 {
                    set.push(quad(
                        u64::from((corner * 256) | ((corner * 256) << 16)),
                        0x03,
                    ));
                } else {
                    let [s, t] = [0; 2].map(|_: u32| random.below(1024) as f32 / 512.0 * q);
                    let pair = u64::from(s.to_bits()) | u64::from(t.to_bits()) << 32;
                    set.push(quad(pair, 0x02));
                }
                set.push(quad(u64::from(x | y << 16) | 1 << 40, 0x05));
            }
        }
    }
    words.push(tag(set.len(), 0));
    words.extend(set);
    probe.send(TO_CHIP, LIST, words.as_flattened(), 0x101);
    probe.orders.push(Order::Wait(TO_CHIP, 0x100, 0));
}

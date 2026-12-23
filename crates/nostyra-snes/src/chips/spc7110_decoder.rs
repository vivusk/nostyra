//! The SPC7110's decompressor: an adaptive binary arithmetic coder whose contexts come
//! from neighbouring pixels, for tiles of 1, 2 or 4 bits per pixel.

use crate::state_codec::state_fields;

/// (width of the less likely half, state after it, state after a renormalizing likely
/// bit). In `SWAPS`, the less likely bit also changes which bit is the likely one.
const STATES: [(u8, u8, u8); 53] = [
    (0x5A, 1, 1),
    (0x25, 6, 2),
    (0x11, 8, 3),
    (0x08, 10, 4),
    (0x03, 12, 5),
    (0x01, 15, 5),
    (0x5A, 7, 7),
    (0x3F, 19, 8),
    (0x2C, 21, 9),
    (0x20, 22, 10),
    (0x17, 23, 11),
    (0x11, 25, 12),
    (0x0C, 26, 13),
    (0x09, 28, 14),
    (0x07, 29, 15),
    (0x05, 31, 16),
    (0x04, 32, 17),
    (0x03, 34, 18),
    (0x02, 35, 5),
    (0x5A, 20, 20),
    (0x48, 39, 21),
    (0x3A, 40, 22),
    (0x2E, 42, 23),
    (0x26, 44, 24),
    (0x1F, 45, 25),
    (0x19, 46, 26),
    (0x15, 25, 27),
    (0x11, 26, 28),
    (0x0E, 26, 29),
    (0x0B, 27, 30),
    (0x09, 28, 31),
    (0x08, 29, 32),
    (0x07, 30, 33),
    (0x05, 31, 34),
    (0x04, 33, 35),
    (0x04, 33, 36),
    (0x03, 34, 37),
    (0x02, 35, 38),
    (0x02, 36, 5),
    (0x58, 39, 40),
    (0x4D, 47, 41),
    (0x43, 48, 42),
    (0x3B, 49, 43),
    (0x34, 50, 44),
    (0x2E, 51, 45),
    (0x29, 44, 46),
    (0x25, 45, 24),
    (0x56, 47, 48),
    (0x4F, 47, 49),
    (0x47, 48, 50),
    (0x41, 49, 51),
    (0x3C, 50, 52),
    (0x37, 51, 43),
];
const SWAPS: [u8; 5] = [0, 6, 19, 39, 47];
const CONTEXTS: usize = 32;

/// Where the compressed bytes come from.
pub trait Source {
    fn byte(&self, offset: u32) -> u8;
}

#[derive(Clone, Copy)]
pub struct Decoder {
    /// 0, 1 or 2: 1, 2 or 4 bits per pixel.
    mode: u8,
    source: u32,
    value: u8,
    input: u8,
    input_bits: u8,
    range: u8,
    /// Per context: state number, and the likely bit in bit 7.
    contexts: [u8; CONTEXTS],
    /// The latest pixels, newest in the low bits.
    pixels: u64,
    /// Colours from most to least recently used, first in the low four bits.
    recent: u64,
    /// Finished bytes, for 4 bits per pixel a whole tile.
    output: [u8; 32],
    ready: u8,
    taken: u8,
}

state_fields!(Decoder: mode, source, value, input, input_bits, range, contexts, pixels, recent,
    output, ready, taken);

impl Default for Decoder {
    fn default() -> Self {
        Self {
            mode: 0,
            source: 0,
            value: 0,
            input: 0,
            input_bits: 8,
            range: 0xFF,
            contexts: [0; CONTEXTS],
            pixels: 0,
            recent: 0xFEDC_BA98_7654_3210,
            output: [0; 32],
            ready: 0,
            taken: 0,
        }
    }
}

impl Decoder {
    pub fn new(mode: u8, source: u32, rom: &impl Source) -> Self {
        Self {
            mode,
            source: source.wrapping_add(2),
            value: rom.byte(source),
            input: rom.byte(source.wrapping_add(1)),
            ..Self::default()
        }
    }

    /// Repairs indexes that a damaged save state may have broken.
    pub fn check(&mut self) {
        for context in &mut self.contexts {
            if usize::from(*context & 0x7F) >= STATES.len() {
                *context = 0;
            }
        }
        self.ready = self.ready.min(32);
        self.taken = self.taken.min(self.ready);
        self.input_bits = self.input_bits.clamp(1, 8);
        self.range |= 0x40;
    }

    #[inline]
    pub fn next(&mut self, rom: &impl Source) -> u8 {
        if self.taken == self.ready {
            self.taken = 0;
            self.ready = match self.mode {
                0 => self.row_of_1bpp(rom),
                1 => self.row_of_2bpp(rom),
                _ => self.tile_of_4bpp(rom),
            };
        }
        let value = self.output[usize::from(self.taken)];
        self.taken += 1;
        value
    }

    /// Decodes one bit: whether it was the less likely one, and its value.
    #[inline]
    fn bit(&mut self, context: usize, rom: &impl Source) -> (u8, u8) {
        let cell = self.contexts[context];
        let (likely, state) = (cell >> 7, cell & 0x7F);
        let (width, after_unlikely, after_likely) = STATES[usize::from(state)];
        let boundary = self.range - width;
        let unlikely = self.value > boundary;
        if unlikely {
            self.value = self.value - boundary - 1;
            self.range = width - 1;
            let swap = u8::from(SWAPS.contains(&state));
            self.contexts[context] = (likely ^ swap) << 7 | after_unlikely;
        } else {
            self.range = boundary;
            if boundary < 0x7F {
                self.contexts[context] = likely << 7 | after_likely;
            }
        }
        while self.range < 0x7F {
            self.range = self.range << 1 | 1;
            self.value = self.value << 1 | self.input >> 7;
            self.input <<= 1;
            self.input_bits -= 1;
            if self.input_bits == 0 {
                self.input = rom.byte(self.source);
                self.source = self.source.wrapping_add(1);
                self.input_bits = 8;
            }
        }
        (u8::from(unlikely), u8::from(unlikely) ^ likely)
    }

    fn row_of_1bpp(&mut self, rom: &impl Source) -> u8 {
        for half in [0, 15] {
            // The bits decoded so far in this half choose the context.
            let mut path = 0;
            for bit in 0..4 {
                let (_, value) = self.bit(half + (1 << bit) - 1 + path, rom);
                path = path << 1 | usize::from(value);
                // Bits say whether the pixel differs from the one two rows up.
                let above = (self.pixels >> 15) as u8 & 1;
                self.pixels = self.pixels << 1 | u64::from(value ^ above);
            }
        }
        self.output[0] = self.pixels as u8;
        1
    }

    fn row_of_2bpp(&mut self, rom: &impl Source) -> u8 {
        for _ in 0..8 {
            let near = [self.pixels >> 2, self.pixels >> 14, self.pixels >> 16].map(|p| p & 3);
            let first = likeness(near);
            let colours = self.rank(near);
            let (_, high) = self.bit(first, rom);
            let (_, low) = self.bit(5 + first * 2 + usize::from(high), rom);
            self.pixels = self.pixels << 2 | colours >> ((high << 1 | low) * 4) & 3;
        }
        self.output[0] = gather(self.pixels, 2, 1);
        self.output[1] = gather(self.pixels, 2, 0);
        2
    }

    fn tile_of_4bpp(&mut self, rom: &impl Source) -> u8 {
        for row in 0..8 {
            for _ in 0..8 {
                let near = [self.pixels, self.pixels >> 28, self.pixels >> 32].map(|p| p & 15);
                let like = likeness(near);
                let colours = self.rank(near);
                let mut index = 0;
                for bit in 0..4 {
                    let context = match (bit, index) {
                        (0, _) => 0,
                        (1, _) => 1 + index,
                        // Only colours used very recently look at the neighbours.
                        (2, 0 | 1) => 3 + index * 5 + like,
                        (2, _) => 11 + index,
                        (_, 0 | 1) => 15 + index * 5 + like,
                        _ => 23 + index,
                    };
                    index = index << 1 | usize::from(self.bit(context, rom).1);
                }
                self.pixels = self.pixels << 4 | colours >> (index * 4) & 15;
            }
            for (at, plane) in [(0, 3), (1, 2), (16, 1), (17, 0)] {
                self.output[row * 2 + at] = gather(self.pixels, 4, plane);
            }
        }
        32
    }

    /// Notes the left neighbour as the most recent colour, and returns the colours ranked
    /// with the three neighbours in front.
    fn rank(&mut self, near: [u64; 3]) -> u64 {
        self.recent = to_front(self.recent, near[0]);
        near.iter()
            .rev()
            .fold(self.recent, |order, &colour| to_front(order, colour))
    }
}

/// Moves one of the sixteen 4-bit entries to the low end.
#[inline]
fn to_front(order: u64, colour: u64) -> u64 {
    let mut at = 0;
    while at < 60 && order >> at & 15 != colour {
        at += 4;
    }
    let before = order & ((1 << at) - 1);
    let after = order & !(((1 << at) - 1) << 4 | 15);
    after | before << 4 | colour
}

/// How the left, upper and upper left neighbours resemble each other.
fn likeness([left, up, corner]: [u64; 3]) -> usize {
    match (left == up, up == corner, left == corner) {
        (true, true, _) => 0,
        (true, false, _) => 1,
        (false, true, _) => 2,
        (false, false, true) => 3,
        _ => 4,
    }
}

/// One bit plane of the newest eight pixels.
fn gather(pixels: u64, width: u32, plane: u32) -> u8 {
    (0..8).fold(0, |byte, i| {
        byte | ((pixels >> (i * width + plane) & 1) as u8) << i
    })
}

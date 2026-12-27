//! What tests and the web share. The module around this one has `PlusDecoder` and
//! `PLUS_SAMPLES`.

use super::{PlusDecoder, PLUS_SAMPLES};

/// A piece of music.
#[derive(Clone, Copy)]
pub struct Piece {
    pub file: &'static [u8],
    /// Some samples of another decoder.
    #[allow(dead_code)] // not on the web
    pub others: &'static [u8],
    pub is_single: bool,
    /// The size of a block.
    pub size: usize,
    /// The hash of our samples.
    pub hash: u64,
}

pub const PIECES: [Piece; 3] = [
    Piece {
        file: include_bytes!("two.at3"),
        others: include_bytes!("two.samples"),
        is_single: false,
        size: 376,
        hash: 0x4671_CEE4_8C1E_CECD,
    },
    Piece {
        file: include_bytes!("large.at3"),
        others: include_bytes!("large.samples"),
        is_single: false,
        size: 800,
        hash: 0x2EEE_54F9_A7D4_5D0C,
    },
    Piece {
        file: include_bytes!("one.at3"),
        others: include_bytes!("one.samples"),
        is_single: true,
        size: 200,
        hash: 0xE65E_D909_271D_4D59,
    },
];

impl Piece {
    pub fn blocks(&self) -> impl Iterator<Item = &'static [u8]> {
        let data = self.file.windows(4).position(|name| name == b"data");
        let blocks = data.map_or(&[][..], |data| &self.file[data + 8..]);
        blocks.chunks_exact(self.size)
    }

    /// All samples, and their hash (FNV-1a).
    pub fn decode(&self) -> (Vec<[i16; 2]>, u64) {
        let mut decoder = PlusDecoder::default();
        let mut samples = Vec::with_capacity(48 * PLUS_SAMPLES);
        for block in self.blocks() {
            samples.extend(decoder.decode(self.is_single, block).1);
        }
        let bytes = samples.iter().flatten().flat_map(|side| side.to_le_bytes());
        let hash = bytes.fold(0xCBF2_9CE4_8422_2325, |hash: u64, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
        });
        (samples, hash)
    }
}

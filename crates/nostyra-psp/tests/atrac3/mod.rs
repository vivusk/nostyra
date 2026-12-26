//! What tests and the web share. The module around this one has `MusicDecoder`, `Format` and
//! `SAMPLES`.

use super::{Format, MusicDecoder, SAMPLES};

/// A file, some samples of another decoder, how it is written, and the hash of our samples.
type Piece = (&'static [u8], &'static [u8], Format, u64);

pub const PIECES: [Piece; 2] = [
    (
        include_bytes!("shared.at3"),
        include_bytes!("shared.samples"),
        Format {
            block: 192,
            is_shared: true,
            is_single: false,
        },
        0x3C51_7D63_971A_89B8,
    ),
    (
        include_bytes!("apart.at3"),
        include_bytes!("apart.samples"),
        Format {
            block: 384,
            is_shared: false,
            is_single: false,
        },
        0x780B_1F53_2D91_252F,
    ),
];

pub fn blocks(file: &[u8], format: Format) -> impl Iterator<Item = &[u8]> {
    let data = file.windows(4).position(|name| name == b"data");
    let blocks = data.map_or(&[][..], |data| &file[data + 8..]);
    blocks.chunks_exact(format.block as usize)
}

/// The samples of a whole file, and their hash (FNV-1a).
pub fn decode(file: &[u8], format: Format) -> (Vec<[i16; 2]>, u64) {
    let mut decoder = MusicDecoder::default();
    let mut samples = Vec::with_capacity(16 * SAMPLES);
    for block in blocks(file, format) {
        samples.extend(decoder.decode(format, block).1);
    }
    let mut hash = 0xCBF2_9CE4_8422_2325;
    for byte in samples
        .iter()
        .flatten()
        .flat_map(|sample| sample.to_le_bytes())
    {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3);
    }
    (samples, hash)
}

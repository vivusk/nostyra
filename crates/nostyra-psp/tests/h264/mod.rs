//! What tests, the comparison with other decoders and the web share. The module around this
//! one has `Decoder` and `Picture`.

use super::{Decoder, Picture};

/// The streams that are here, how many pictures they have, and the sums of what ffmpeg makes
/// of them. They were made with x264 from pictures of our own.
pub const STREAMS: [(&[u8], usize, u64); 3] = [
    (include_bytes!("motion.h264"), 14, 0x3F4F_BB2F_2DEA_0EF4),
    (include_bytes!("fade.h264"), 10, 0xB9D6_B97E_FFF5_DC00),
    (include_bytes!("noise.h264"), 3, 0xC15C_900D_9C03_BA97),
];

/// The units of each picture. A picture begins with a delimiter, or with parameters after
/// another picture.
pub fn pictures(stream: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut is_complete = true;
    for at in 0..stream.len().saturating_sub(3) {
        if !stream[at..].starts_with(&[0, 0, 1]) {
            continue;
        }
        let kind = stream[at + 3] & 31;
        if is_complete && (matches!(kind, 7..=9) || starts.is_empty()) {
            starts.push(at);
            is_complete = false;
        }
        is_complete |= matches!(kind, 1 | 5);
    }
    starts.push(stream.len());
    let parts = starts.windows(2);
    parts.map(|part| &stream[part[0]..part[1]]).collect()
}

/// A number for pictures.
pub struct Sum(pub u64);

impl Default for Sum {
    fn default() -> Self {
        Self(0xCBF2_9CE4_8422_2325)
    }
}

impl Sum {
    pub fn add(&mut self, picture: &Picture) {
        for &byte in picture.planes.iter().flatten() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3);
        }
    }
}

/// Decodes a whole stream. `next` gets the decoder after each picture that it was given.
pub fn run(stream: &[u8], mut next: impl FnMut(&mut Decoder)) -> (usize, u64) {
    let mut decoder = Decoder::default();
    let (mut count, mut sum) = (0, Sum::default());
    for part in pictures(stream) {
        if decoder.decode(part).has_picture {
            sum.add(decoder.picture());
            count += 1;
        }
        next(&mut decoder);
    }
    if decoder.end() {
        sum.add(decoder.picture());
        count += 1;
    }
    (count, sum.0)
}

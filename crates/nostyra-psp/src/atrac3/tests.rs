use super::pieces::{blocks, decode, PIECES};
use super::synthesis::{transform, BAND};
use super::*;

/// The samples of `*.samples` are so far from each other.
const STEP: usize = 61;

#[test]
fn the_transform_is_what_its_formula_says() {
    let input: [f32; BAND] = std::array::from_fn(|i| ((i * i * 37 + 11 * i) % 201) as f32 - 100.0);
    let mut output = input;
    transform(&mut output);
    for (n, output) in output.into_iter().enumerate() {
        let parts = input.iter().enumerate().map(|(k, &x)| {
            let angle = (n as f64 + 0.5) * (k as f64 + 0.5) / BAND as f64;
            f64::from(x) * (std::f64::consts::PI * angle).cos()
        });
        assert!((parts.sum::<f64>() - f64::from(output)).abs() < 0.01, "{n}");
    }
}

#[test]
fn music_sounds_as_with_another_decoder_and_the_same_everywhere() {
    for (file, other, format, expected) in PIECES {
        let (samples, hash) = decode(file, format);
        let others = other.as_chunks::<4>().0.iter();
        for (i, other) in others.enumerate().map(|(i, other)| (STEP * i, other)) {
            // See the README there.
            if format.is_shared && i % SAMPLES < 160 {
                continue;
            }
            let other = [[other[0], other[1]], [other[2], other[3]]].map(i16::from_le_bytes);
            for (mine, other) in samples[i].into_iter().zip(other) {
                assert!(mine.abs_diff(other) <= 1, "{i}: {mine} {other}");
            }
        }
        assert_eq!(hash, expected, "{hash:#x}");
    }
}

/// Whatever bytes there are, nothing breaks, and good blocks sound as before after some time.
#[test]
fn damaged_blocks_do_no_harm() {
    let mut state = 1_u64;
    let mut random = move || {
        state = state.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
        (state >> 33) as usize
    };
    let rounds = std::env::var("NOISE").map_or(20, |rounds| rounds.parse().unwrap_or(20));
    for (file, _, format, _) in PIECES {
        let good: Vec<&[u8]> = blocks(file, format).collect();
        let (mut decoder, mut fresh) = (Decoder::default(), Decoder::default());
        let mut refused = 0;
        for _ in 0..50 * rounds {
            let mut block = good[random() % good.len()].to_vec();
            for _ in 0..random() % 6 {
                let at = random() % block.len();
                block[at] = random() as u8;
            }
            if random() % 8 == 0 {
                block
                    .iter_mut()
                    .skip(1)
                    .for_each(|byte| *byte = random() as u8);
            }
            refused += u32::from(decoder.decode(format, &block).0.is_err());
        }
        assert!(refused > 0);
        assert!(decoder.decode(format, &good[0][1..]).0.is_err());
        assert!(decoder.decode(Format::default(), &[]).0.is_err());
        for (i, block) in good.iter().enumerate() {
            let samples = [&mut decoder, &mut fresh].map(|d| d.decode(format, block).1);
            assert!(i < 3 || samples[0] == samples[1], "{i}");
        }
    }
}

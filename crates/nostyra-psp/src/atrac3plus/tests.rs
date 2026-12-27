use super::pieces::PIECES;
use super::*;

/// The samples of `*.samples` are so far from each other.
const STEP: usize = 61;

#[test]
fn music_sounds_as_with_another_decoder_and_the_same_everywhere() {
    for piece in PIECES {
        let (samples, hash) = piece.decode();
        let others = piece.others.as_chunks::<4>().0;
        assert_eq!(others.len(), samples.len().div_ceil(STEP));
        for (i, other) in others.iter().enumerate() {
            let other = [[other[0], other[1]], [other[2], other[3]]].map(i16::from_le_bytes);
            for (mine, other) in samples[STEP * i].into_iter().zip(other) {
                assert!(mine.abs_diff(other) <= 1, "{i}: {mine} {other}");
            }
        }
        assert_eq!(hash, piece.hash, "{hash:#x}");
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
    for piece in PIECES {
        let good: Vec<&[u8]> = piece.blocks().collect();
        let (mut decoder, mut fresh) = (Decoder::default(), Decoder::default());
        let mut refused = 0;
        for _ in 0..50 * rounds {
            let mut block = good[random() % good.len()].to_vec();
            for _ in 0..random() % 6 {
                let at = random() % block.len();
                block[at] = random() as u8;
            }
            if random() % 8 == 0 {
                block.fill_with(|| random() as u8);
                block[0] = good[0][0];
            }
            block.truncate(block.len() - random() % 3 / 2 * (random() % block.len()));
            refused += u32::from(decoder.decode(piece.is_single, &block).0.is_err());
        }
        assert!(refused > 0);
        // The windows of the last two blocks count.
        for _ in 0..2 {
            assert!(decoder.decode(piece.is_single, &[]).0.is_err());
        }
        for (i, block) in good.iter().enumerate() {
            let samples = [&mut decoder, &mut fresh].map(|d| d.decode(piece.is_single, block).1);
            assert!(i < 2 || samples[0] == samples[1], "{i}");
        }
    }
}

/// Whatever a state has, nothing breaks.
#[test]
fn damaged_states_do_no_harm() {
    let mut size = StateCodec::measure(0, 1);
    Decoder::default().sync(&mut size);
    let mut state = vec![0; size.position()];
    for value in [0xFF, 0x7F, 0x80, 0x3F, 0x01] {
        state.fill(value);
        let mut decoder = Decoder::default();
        decoder.sync(&mut StateCodec::load(&state, 0, 1));
        for piece in PIECES {
            for block in piece.blocks().take(4) {
                assert!(decoder.decode(piece.is_single, block).0.is_ok());
            }
        }
    }
}

use super::*;
use streams::{pictures, run, Sum, STREAMS};

#[path = "../../tests/h264/mod.rs"]
mod streams;

const MOTION: &[u8] = STREAMS[0].0;
const NOISE: &[u8] = STREAMS[2].0;

fn save(decoder: &mut Decoder) -> Vec<u8> {
    let mut codec = StateCodec::measure(0, 1);
    decoder.sync(&mut codec);
    let mut bytes = vec![0; codec.position()];
    decoder.sync(&mut StateCodec::save(&mut bytes, 0, 1));
    bytes
}

#[test]
fn pictures_are_as_another_decoder_makes_them() {
    for (stream, count, sum) in STREAMS {
        assert_eq!(run(stream, |_| {}), (count, sum));
        let through_states = run(stream, |decoder| {
            let state = save(decoder);
            // Another film was there before.
            *decoder = Decoder::default();
            decoder.decode(pictures(NOISE)[0]);
            decoder.sync(&mut StateCodec::load(&state, 0, 1));
            assert!(save(decoder) == state);
        });
        assert_eq!(through_states, (count, sum));
    }
}

/// A state always has the same size.
#[test]
fn states_do_not_grow() {
    let mut decoder = Decoder::default();
    let empty = save(&mut decoder).len();
    decoder.decode(pictures(MOTION)[0]);
    assert_eq!(save(&mut decoder).len(), empty);
}

struct Random(u32);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as usize % end
    }
}

/// Whatever comes, it ends, and with the same pictures everywhere.
#[test]
fn damaged_streams_do_no_harm() {
    let mut random = Random(7);
    let mut sum = Sum::default();
    let mut troubles = 0;
    for round in 0..600 {
        let stream = STREAMS[round % 3].0;
        let mut decoder = Decoder::default();
        for part in pictures(stream).into_iter().take(6) {
            let mut part = part.to_vec();
            match random.below(4) {
                0 => part.truncate(random.below(part.len())),
                1 => {
                    for _ in 0..=random.below(8) {
                        let at = random.below(part.len());
                        part[at] ^= 1 << random.below(8);
                    }
                }
                2 => {
                    // Mostly the heads.
                    let at = random.below(part.len().min(60));
                    part[at] = random.below(256) as u8;
                }
                _ => {}
            }
            let found = decoder.decode(&part);
            troubles += usize::from(found.trouble.is_some());
            if found.has_picture {
                sum.add(decoder.picture());
            }
        }
        decoder.end();
    }
    assert!(troubles > 300, "{troubles}");
    assert_eq!(sum.0, 0x2477_032C_7467_7827, "{troubles}");
}

#[test]
fn damaged_states_do_no_harm() {
    let mut random = Random(8);
    let mut decoder = Decoder::default();
    let parts = pictures(MOTION);
    for part in &parts[..4] {
        decoder.decode(part);
    }
    let state = save(&mut decoder);
    for _ in 0..300 {
        let mut state = state.clone();
        for _ in 0..4 {
            let at = random.below(120);
            state[at] = [0, 0x7F, 0x80, 0xFF, random.below(256) as u8][random.below(5)];
        }
        decoder.sync(&mut StateCodec::load(&state, 0, 1));
        for part in &parts[4..7] {
            decoder.decode(part);
        }
        decoder.end();
    }
}

#[test]
fn other_streams_are_refused_with_a_word() {
    // The set of parameters of the first stream with another profile.
    let mut part = pictures(MOTION)[0].to_vec();
    let at = part.windows(4).position(|bytes| bytes == [0, 0, 1, 0x67]);
    part[at.expect("it is there") + 4] = 100;
    let mut decoder = Decoder::default();
    let found = decoder.decode(&part);
    assert_eq!(found.trouble, Some(Trouble::Unsupported("profile")));
    assert!(!found.has_picture);
}

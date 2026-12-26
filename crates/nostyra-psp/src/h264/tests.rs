use super::streams::{pictures, run, Sum, STREAMS};
use super::*;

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

/// The last picture of a film is shown even if another one follows with another size.
#[test]
fn films_can_follow_each_other() {
    let all: Vec<&[u8]> = STREAMS
        .iter()
        .flat_map(|stream| pictures(stream.0))
        .collect();
    let mut decoder = Decoder::default();
    let mut sizes = Vec::new();
    for part in all {
        if decoder.decode(part).has_picture {
            sizes.push(decoder.picture().size);
        }
        let state = save(&mut decoder);
        decoder = Decoder::default();
        decoder.sync(&mut StateCodec::load(&state, 0, 1));
    }
    assert!(decoder.end());
    sizes.push(decoder.picture().size);
    let expected = STREAMS.iter().flat_map(|&(stream, count, _)| {
        let mut decoder = Decoder::default();
        decoder.decode(pictures(stream)[0]);
        let size = decoder.pictures[0].size;
        std::iter::repeat_n(size, count)
    });
    assert_eq!(sizes, expected.collect::<Vec<_>>());
}

/// One that waits has a place beside two that others are made from.
#[test]
fn three_pictures_are_kept() {
    let mut decoder = Decoder::default();
    for part in &pictures(MOTION)[..6] {
        decoder.decode(part);
    }
    decoder.pictures.truncate(2);
    assert_eq!(decoder.pictures.len(), 2);
    let [wide, high] = decoder.pictures[0].size;
    for picture in &mut decoder.pictures {
        (picture.is_reference, picture.waits) = (true, false);
    }
    decoder.pictures.push(Picture {
        size: [wide, high],
        planes: [256, 64, 64].map(|size| vec![7; size * wide * high]),
        still: vec![0; wide * high],
        waits: true,
        ..Picture::default()
    });
    decoder.drop_unused();
    let state = save(&mut decoder);
    let mut other = Decoder::default();
    other.sync(&mut StateCodec::load(&state, 0, 1));
    for mut decoder in [decoder, other] {
        assert_eq!(decoder.pictures.len(), 3);
        assert!(decoder.end());
        assert_eq!(decoder.picture().planes[0][0], 7);
        assert_eq!(decoder.pictures.len(), 2);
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
    assert_eq!(sum.0, 0xC855_C32D_CE36_E73B, "{troubles}");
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

    // The same in the middle of a film: nothing is decoded with the old one.
    let good = pictures(MOTION);
    decoder.decode(good[0]);
    decoder.decode(&part);
    // A state has all that is left then.
    let state = save(&mut decoder);
    let mut other = Decoder::default();
    other.sync(&mut StateCodec::load(&state, 0, 1));
    assert!(save(&mut other) == state);
    let found = decoder.decode(good[1]);
    assert_eq!(found.trouble, Some(Trouble::Damaged));

    // Settings with variable length codes, which are number 1 and only for others.
    let mut part = vec![0, 0, 1, 0x68, 0b0101_0000, 0x80];
    part.extend(good[0]);
    let mut decoder = Decoder::default();
    assert_eq!(decoder.decode(&part).trouble, None);
    assert!(decoder.end());
    // Number 0 is what the pictures use.
    let mut part = good[0].to_vec();
    let at = part.windows(4).position(|bytes| bytes == [0, 0, 1, 0x68]);
    part[at.expect("it is there") + 4] &= 0b1101_1111;
    let found = Decoder::default().decode(&part);
    assert_eq!(found.trouble, Some(Trouble::Unsupported("parameters")));
}

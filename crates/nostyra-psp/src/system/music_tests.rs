use nostyra_core_kit::SavedState;

use super::super::dialog_tests::call;
use super::super::idle_console;
use super::*;
use crate::atrac3plus::pieces::PIECES;

const SONG: &[u8] = include_bytes!("../../tests/atrac3/shared.at3");
const FILE: u32 = 0x0890_0000;
const BUFFER: u32 = 0x0891_0000;
const OUTPUT: u32 = 0x0892_0000;
const WORDS: u32 = 0x0893_0000;
/// The first number for ATRAC3.
const ID: u32 = 2;
/// Samples that are heard, and those of the loop.
const LENGTH: usize = 15_191;
const LOOP: [usize; 2] = [4000, 9000];

/// What a function gives, and the words that it writes.
fn ask(c: &mut Console, name: &str, count: usize) -> (u32, Vec<u32>) {
    let mut arguments = vec![ID];
    arguments.extend((0..count as u32).map(|i| WORDS + 4 * i));
    let result = call(c, name, &arguments);
    let words = (0..count as u32).map(|i| c.read_word(WORDS + 4 * i));
    (result, words.collect())
}

/// Decodes one block: what the function gives, the samples, and the two other numbers.
fn decode(c: &mut Console) -> (u32, Vec<u8>, [u32; 2]) {
    let arguments = [ID, OUTPUT, WORDS, WORDS + 4, WORDS + 8];
    let result = call(c, "sceAtracDecodeData", &arguments);
    let [count, is_over, rest] = [0, 4, 8].map(|i| c.read_word(WORDS + i));
    let samples = c.read_bytes(OUTPUT, 4 * count as usize);
    (result, samples, [is_over, rest])
}

/// All samples of the song at once.
fn whole_song() -> Vec<u8> {
    let mut c = idle_console();
    c.write_bytes(FILE, SONG);
    let id = call(
        &mut c,
        "sceAtracSetDataAndGetID",
        &[FILE, SONG.len() as u32],
    );
    assert_eq!(id, ID);
    assert_eq!(ask(&mut c, "sceAtracGetNextSample", 1), (0, vec![955]));
    let mut samples = Vec::new();
    loop {
        let (result, more, [is_over, rest]) = decode(&mut c);
        assert_eq!((result, rest), (0, u32::MAX));
        samples.extend(more);
        if is_over != 0 {
            break;
        }
    }
    assert_eq!(samples.len(), 4 * LENGTH);
    let (result, more, [is_over, _]) = decode(&mut c);
    assert_eq!((result, more.len(), is_over), (0x8063_0024, 0, 1));
    let position = call(&mut c, "sceAtracGetNextDecodePosition", &[ID, WORDS]);
    assert_eq!(position, 0x8063_0024);
    samples
}

fn part(song: &[u8], from: usize, to: usize) -> &[u8] {
    &song[4 * from..4 * to]
}

/// The song with its loop, up to the end of the block with the loop's end each time.
fn with_loops(song: &[u8], loops: usize) -> Vec<u8> {
    let end = 955 + 1024 * (LOOP[1] - 955).div_ceil(1024);
    let mut samples = part(song, 0, end).to_vec();
    for _ in 0..loops {
        samples.extend(part(song, LOOP[0], end));
    }
    samples.extend(part(song, end, LENGTH));
    samples
}

/// Gives the buffer some of what it asks for.
fn feed(c: &mut Console, most: u32) {
    let (result, words) = ask(c, "sceAtracGetStreamDataInfo", 3);
    assert_eq!(result, 0);
    let (to, count, from) = (words[0], words[1].min(most), words[2] as usize);
    if count > 0 {
        assert!((BUFFER..=BUFFER + 0x1000).contains(&to));
        let result = call(c, "sceAtracAddStreamData", &[ID, words[1] + 1]);
        assert_eq!(result, 0x8063_0018);
        c.write_bytes(to, &SONG[from..from + count as usize]);
        assert_eq!(call(c, "sceAtracAddStreamData", &[ID, count]), 0);
    }
}

#[test]
fn a_song_in_memory_can_be_asked_everything() {
    let mut c = idle_console();
    let c = &mut c;
    let song = whole_song();
    c.write_bytes(FILE, SONG);
    call(c, "sceAtracSetDataAndGetID", &[FILE, SONG.len() as u32]);
    let numbers = [LENGTH - 1, LOOP[0], LOOP[1]].map(|number| number as u32);
    for (name, words) in [
        ("sceAtracGetSoundSample", &numbers[..]),
        ("sceAtracGetMaxSample", &[1024]),
        ("sceAtracGetChannel", &[2]),
        ("sceAtracGetBitrate", &[66]),
        ("sceAtracGetRemainFrame", &[u32::MAX]),
        ("sceAtracGetNextDecodePosition", &[0]),
        ("sceAtracGetLoopStatus", &[0, 1]),
        ("sceAtracGetInternalErrorInfo", &[0]),
        ("sceAtracGetStreamDataInfo", &[FILE, 0, 0]),
    ] {
        assert_eq!(ask(c, name, words.len()), (0, words.to_vec()), "{name}");
    }
    assert_eq!(call(c, "sceAtracAddStreamData", &[ID, 0]), 0x8063_0009);
    assert_eq!(call(c, "sceAtracGetSecondBufferInfo", &[ID]), 0x8063_0022);
    // From anywhere it sounds as from the beginning.
    for sample in [5000, 0, 3002, 3003, 3004, LENGTH - 1] {
        let arguments = [ID, sample as u32, 0, 0];
        assert_eq!(call(c, "sceAtracResetPlayPosition", &arguments), 0);
        let (_, samples, _) = decode(c);
        let end = sample + samples.len() / 4;
        assert!((end + 69) % 1024 == 0 || end == LENGTH);
        assert_eq!(samples, part(&song, sample, end), "{sample}");
    }
    assert_eq!(call(c, "sceAtracReleaseAtracID", &[ID]), 0);
    assert_eq!(call(c, "sceAtracReleaseAtracID", &[ID]), 0x8063_0005);
}

#[test]
fn loops_are_played_from_memory_and_from_a_stream() {
    let song = whole_song();
    let expected = with_loops(&song, 2);
    for (given, size, most) in [
        (SONG.len() as u32, SONG.len() as u32, 0),
        (1000, 0x1000, u32::MAX),
        (1000, 0x1000, 77),
        // All of it fits in the end.
        (600, 0x1000, 500),
        (340, 0x400, 200),
        (0x400, 0x400, u32::MAX),
        (0x633, 0x633, 100),
    ] {
        let mut c = idle_console();
        c.write_bytes(BUFFER, &SONG[..given as usize]);
        let arguments = [BUFFER, given, size];
        let id = call(&mut c, "sceAtracSetHalfwayBufferAndGetID", &arguments);
        assert_eq!(id, ID);
        assert_eq!(call(&mut c, "sceAtracSetLoopNum", &[ID, 2]), 0);
        let mut samples = Vec::new();
        for _ in 0..1000 {
            feed(&mut c, most);
            let (result, more, [is_over, _]) = decode(&mut c);
            assert!([0, 0x8063_0023].contains(&result), "{result:x}");
            samples.extend(more);
            if result == 0 && is_over != 0 {
                break;
            }
        }
        assert_eq!(samples.len(), expected.len());
        assert!(samples == expected, "{given} {size} {most}");
    }
}

#[test]
fn a_stream_goes_on_elsewhere_and_after_a_state() {
    let song = whole_song();
    let mut c = idle_console();
    c.write_bytes(BUFFER, &SONG[..0x400]);
    call(&mut c, "sceAtracSetDataAndGetID", &[BUFFER, 0x400]);
    decode(&mut c);
    let reset =
        |c: &mut Console, count| call(c, "sceAtracResetPlayPosition", &[ID, 5000, count, 0]);
    let arguments = [ID, 5000, WORDS];
    let result = call(&mut c, "sceAtracGetBufferInfoForReseting", &arguments);
    assert_eq!(result, 0);
    let words = [0, 1, 2, 3].map(|i| c.read_word(WORDS + 4 * i));
    let head = SONG.len() as u32 - 16 * 192;
    assert_eq!(words, [BUFFER, 960, 384, head + 4 * 192]);
    let from = words[3] as usize;
    c.write_bytes(BUFFER, &SONG[from..from + 500]);
    assert_eq!(reset(&mut c, 383), 0x8063_0016);
    assert_eq!(reset(&mut c, 500), 0);
    let mut samples = decode(&mut c).1;
    let mut state = vec![0; c.state_size()];
    assert!(c.save_state(&mut state));
    let mut again = idle_console();
    assert!(again.load_state(&state));
    for c in [&mut c, &mut again] {
        let mut samples = samples.clone();
        while samples.len() < 4 * (LENGTH - 5000) {
            feed(c, 300);
            samples.extend(decode(c).1);
        }
        assert!(samples == part(&song, 5000, LENGTH));
    }
    samples.clear();
}

#[test]
fn wrong_calls_get_the_errors_of_a_console() {
    let mut c = idle_console();
    let c = &mut c;
    c.write_bytes(FILE, SONG);
    let size = SONG.len() as u32;
    for (name, arguments, result) in [
        (
            "sceAtracSetDataAndGetID",
            &[FILE + 4, size][..],
            0x8063_0006,
        ),
        ("sceAtracSetDataAndGetID", &[FILE, 10], 0x8063_0011),
        ("sceAtracSetDataAndGetID", &[FILE, 80], 0x8063_0008),
        ("sceAtracSetDataAndGetID", &[0, size], 0x8000_0103),
        (
            "sceAtracSetHalfwayBufferAndGetID",
            &[FILE, 200, 100],
            0x8063_0013,
        ),
        ("sceAtracGetAtracID", &[0x1002], 0x8063_0004),
        ("sceAtracGetAtracID", &[0x1001], 2),
        ("sceAtracGetAtracID", &[0x1001], 3),
        ("sceAtracGetAtracID", &[0x1001], 0x8063_0003),
        ("sceAtracGetAtracID", &[0x1000], 0),
        ("sceAtracGetRemainFrame", &[2, 0], 0x8063_0010),
        ("sceAtracDecodeData", &[2, 0, 0, 0, 0], 0x8063_0010),
        ("sceAtracSetLoopNum", &[2, 1], 0x8063_0010),
        ("sceAtracSetData", &[0, FILE, size], 0x8063_0007),
        ("sceAtracSetData", &[1, FILE, size], 0x8063_0005),
        ("sceAtracSetData", &[2, FILE, size], 0),
        ("sceAtracSetData", &[2, FILE, size], 0),
        (
            "sceAtracResetPlayPosition",
            &[2, LENGTH as u32, 0, 0],
            0x8063_0015,
        ),
        ("sceAtracGetRemainFrame", &[7, 0], 0x8063_0005),
        ("sceAtracReleaseAtracID", &[u32::MAX], 0x8063_0005),
    ] {
        assert_eq!(call(c, name, arguments), result, "{name} {arguments:x?}");
    }
}

/// A song of other lengths, made of the blocks of `SONG`.
#[derive(Clone, Copy, Debug)]
struct Shape {
    blocks: u32,
    /// Samples before the first one, and samples that are heard.
    before: u32,
    length: u32,
    repeat: Option<[u32; 2]>,
    /// Bytes of a part that nobody knows. It moves the blocks.
    extra: u32,
}

const BLOCK: u32 = 192;

impl Shape {
    fn file(&self) -> Vec<u8> {
        let mut file = SONG[..12].to_vec();
        let mut part = |name: &[u8], body: &[u8]| {
            file.extend(name);
            file.extend((body.len() as u32).to_le_bytes());
            file.extend(body);
        };
        let bytes = |words: &[u32]| -> Vec<u8> {
            words.iter().flat_map(|word| word.to_le_bytes()).collect()
        };
        part(b"fmt ", &SONG[20..52]);
        part(b"fact", &bytes(&[self.length, self.before]));
        if let Some(repeat) = self.repeat {
            let mut body = [0; 15];
            body[7] = 1;
            (body[11], body[12]) = (repeat[0] + self.before, repeat[1] + self.before);
            part(b"smpl", &bytes(&body));
        }
        part(b"LIST", &vec![0; self.extra as usize]);
        let blocks = SONG[SONG.len() - 16 * BLOCK as usize..].iter().copied();
        let size = (self.blocks * BLOCK) as usize;
        part(b"data", &blocks.cycle().take(size).collect::<Vec<u8>>());
        file
    }
}

/// How a program plays a song.
#[derive(Clone, Copy, Debug)]
struct Plan {
    /// Bytes in the buffer at first, and its size.
    given: u32,
    size: u32,
    /// It adds at most so many bytes, and only before each of so many blocks.
    most: u32,
    every: usize,
    loops: u32,
    /// Before which block it goes to which sample.
    jump: Option<(usize, u32)>,
}

/// Plays up to 150 blocks: each of them, or what went wrong.
fn heard(file: &[u8], plan: Plan) -> Result<Vec<Vec<u8>>, String> {
    let mut c = idle_console();
    let c = &mut c;
    c.fill(BUFFER + plan.size, 256, 0xA5);
    c.write_bytes(BUFFER, &file[..plan.given as usize]);
    let arguments = [BUFFER, plan.given, plan.size];
    let id = call(c, "sceAtracSetHalfwayBufferAndGetID", &arguments);
    assert_eq!(id, ID);
    call(c, "sceAtracSetLoopNum", &[ID, plan.loops]);
    let (mut blocks, mut jump) = (Vec::new(), plan.jump);
    for turn in 0..40_000 {
        if let Some((_, sample)) = jump.take_if(|jump| jump.0 == blocks.len()) {
            let arguments = [ID, sample, WORDS];
            call(c, "sceAtracGetBufferInfoForReseting", &arguments);
            let [to, count, from] = [0, 4, 12].map(|i| c.read_word(WORDS + i));
            c.write_bytes(to, &file[from as usize..][..count as usize]);
            let arguments = [ID, sample, count, 0];
            assert_eq!(call(c, "sceAtracResetPlayPosition", &arguments), 0);
        }
        if turn % plan.every == 0 {
            let (_, words) = ask(c, "sceAtracGetStreamDataInfo", 3);
            let count = words[1].min(plan.most);
            if count > 0 {
                c.write_bytes(words[0], &file[words[2] as usize..][..count as usize]);
                let result = call(c, "sceAtracAddStreamData", &[ID, count]);
                assert_eq!(result, 0);
            }
        }
        let (result, samples, [is_over, _]) = decode(c);
        match result {
            0 => blocks.push(samples),
            0x8063_0023 => {}
            _ => return Err(format!("{result:x} after {} blocks", blocks.len())),
        }
        if is_over != 0 || blocks.len() == 150 {
            let behind = c.read_bytes(BUFFER + plan.size, 256);
            assert_eq!(behind, [0xA5; 256], "behind the buffer");
            return Ok(blocks);
        }
    }
    Err(format!("nothing comes after {} blocks", blocks.len()))
}

/// However a program fills its buffer, it hears the same as if the whole song was in memory.
#[test]
fn all_ways_to_fill_the_buffer_sound_alike() {
    let rounds = std::env::var("NOISE").map_or(20, |rounds| rounds.parse().unwrap_or(20));
    let mut state = 11_u64;
    let mut below = move |end: u32| {
        state = state.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
        (state >> 33) as u32 % end.max(1)
    };
    for _ in 0..15 * rounds {
        let blocks = 6 + below(40);
        let before = [0, 500, 955, 1024, 1024, 2048, 3000][below(7) as usize];
        let length = blocks * 1024 - before - 69 - below(1000);
        let first = below(length);
        let repeat = [first, first + below(length - first)];
        let shape = Shape {
            blocks,
            before,
            length,
            repeat: (below(3) > 0).then_some(repeat),
            extra: 4 * below(100),
        };
        let file = shape.file();
        let end = file.len() as u32;
        let data = end - blocks * BLOCK;
        let size = (data + 3 * BLOCK + below(end)).min(end - 1);
        let least = data + BLOCK;
        let plan = Plan {
            given: [size, least + below(size - least + 1)][below(2) as usize],
            size,
            most: [u32::MAX, 40 + below(2000)][below(2) as usize],
            every: [1, 2, 3, 30][below(4) as usize],
            loops: [0, 1, 2, u32::MAX][below(4) as usize],
            jump: (below(3) == 0).then(|| (below(5) as usize, below(length))),
        };
        let whole = Plan {
            given: end,
            size: end,
            ..plan
        };
        let expected = heard(&file, whole).expect("nothing is missing");
        let samples = heard(&file, plan);
        assert!(
            samples.as_ref() == Ok(&expected),
            "{:?} {shape:?} {plan:?}",
            samples.err()
        );
    }
}

/// What PPSSPP tells for the same file: the loop's end counts, although there is more in the
/// buffer already. It is one byte further there.
#[test]
fn a_loop_can_be_wanted_when_its_end_is_in_the_buffer() {
    let mut c = idle_console();
    let shape = Shape {
        blocks: 30,
        before: 1024,
        length: 25_000,
        repeat: Some([2000, 9000]),
        extra: 0,
    };
    let file = shape.file();
    let data = file.len() as u32 - 30 * BLOCK;
    let size = data + 14 * BLOCK;
    c.write_bytes(BUFFER, &file[..size as usize]);
    let arguments = [BUFFER, size, size];
    call(&mut c, "sceAtracSetHalfwayBufferAndGetID", &arguments);
    call(&mut c, "sceAtracSetLoopNum", &[ID, 1]);
    let (_, words) = ask(&mut c, "sceAtracGetStreamDataInfo", 3);
    let end = data + 10 * BLOCK;
    assert_eq!(words, [BUFFER + end, size - end, data + BLOCK]);
}

/// A part of a block does not fit at the end of the buffer. It goes to the beginning, but not
/// over the first block.
#[test]
fn the_first_block_is_heard_before_something_is_written_there() {
    let mut c = idle_console();
    let shape = Shape {
        blocks: 30,
        before: 0,
        length: 30_000,
        repeat: None,
        extra: 0,
    };
    let file = shape.file();
    let data = file.len() as u32 - 30 * BLOCK;
    let size = data + 5 * BLOCK - 8;
    c.write_bytes(BUFFER, &file[..size as usize]);
    let arguments = [BUFFER, size, size];
    call(&mut c, "sceAtracSetHalfwayBufferAndGetID", &arguments);
    let (_, words) = ask(&mut c, "sceAtracGetStreamDataInfo", 3);
    assert_eq!(words[1..], [0, size]);
    decode(&mut c);
    let (_, words) = ask(&mut c, "sceAtracGetStreamDataInfo", 3);
    assert_eq!(words, [BUFFER + BLOCK - 8, data + 8, size]);
}

/// Heads of files, calls and states of noise.
#[test]
fn noise_does_no_harm() {
    const NAMES: [&str; 18] = [
        "sceAtracGetAtracID",
        "sceAtracReleaseAtracID",
        "sceAtracSetData",
        "sceAtracSetHalfwayBuffer",
        "sceAtracSetDataAndGetID",
        "sceAtracSetHalfwayBufferAndGetID",
        "sceAtracDecodeData",
        "sceAtracDecodeData",
        "sceAtracDecodeData",
        "sceAtracGetRemainFrame",
        "sceAtracGetStreamDataInfo",
        "sceAtracAddStreamData",
        "sceAtracAddStreamData",
        "sceAtracGetNextSample",
        "sceAtracGetSoundSample",
        "sceAtracSetLoopNum",
        "sceAtracGetBufferInfoForReseting",
        "sceAtracResetPlayPosition",
    ];
    let rounds = std::env::var("NOISE").map_or(20, |rounds| rounds.parse().unwrap_or(20));
    let mut state = 5_u64;
    let mut random = move || {
        state = state.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
        (state >> 33) as u32
    };
    let mut c = idle_console();
    let (mut set, mut decoded) = (0, 0);
    for round in 0..400 * rounds {
        if round % 20 == 0 {
            let mut file = SONG.to_vec();
            for _ in 0..random() % 4 {
                // The head is 76 bytes, and there is a loop.
                let at = random() as usize % 0x90;
                file[at] = [0, 1, 0x7F, 0x80, 0xFF, random() as u8][random() as usize % 6];
            }
            c.write_bytes(FILE, &file);
        }
        let name = NAMES[random() as usize % NAMES.len()];
        let mut arguments = [0; 5].map(|_: u32| match random() % 6 {
            0 => random() << 1,
            1 => random() % 4,
            2 => SONG.len() as u32,
            _ => random() % 0x1000,
        });
        if name.ends_with("AndGetID") {
            arguments[0] = FILE;
        } else if name == "sceAtracGetAtracID" {
            arguments[0] = 0x1000 + random() % 2;
        } else {
            arguments[0] = random() % 5;
            if name.starts_with("sceAtracSet") && name != "sceAtracSetLoopNum" {
                arguments[1] = FILE;
            }
        }
        if name.starts_with("sceAtracGet") && name != "sceAtracGetAtracID" {
            arguments[1..].fill(OUTPUT);
        }
        let result = call(&mut c, name, &arguments);
        set += u32::from(name.contains("AndGetID") && result < 4);
        decoded += u32::from(name == "sceAtracDecodeData" && result == 0);
        if round % 200 == 0 {
            for music in &mut c.kernel.music {
                (music.is_taken, music.is_set) = (true, true);
                let song = &mut music.song;
                match random() % 8 {
                    0 => song.length = random(),
                    1 => song.format.block = random() % 400,
                    2 => song.end = random(),
                    3 => music.buffer.at = random() % 0x2000,
                    4 => music.buffer.left = random() % 0x2000,
                    5 => music.buffer.to = random() % 0x2000,
                    6 => music.block = random() % 100,
                    _ => music.sample = random() % 0x8000,
                }
            }
            let mut state = vec![0; c.state_size()];
            assert!(c.save_state(&mut state));
            assert!(c.load_state(&state));
        }
    }
    assert!(set > 10 && decoded > 10, "{set} {decoded}");
}

/// The song with one side: the first unit of each block is all that it has.
fn single() -> Vec<u8> {
    let mut song = SONG.to_vec();
    song[22] = 1;
    song
}

#[test]
fn a_song_with_one_side_is_heard_on_both() {
    let song = single();
    let mut heard = [Vec::new(), Vec::new()];
    let ways = [
        ("sceAtracSetDataAndGetID", 2),
        ("sceAtracSetMOutDataAndGetID", 1),
    ];
    for ((name, sides), heard) in ways.into_iter().zip(&mut heard) {
        let mut c = idle_console();
        c.write_bytes(FILE, &song);
        assert_eq!(call(&mut c, name, &[FILE, song.len() as u32]), ID);
        let words = ask(&mut c, "sceAtracGetOutputChannel", 1);
        assert_eq!(words, (0, vec![sides]));
        assert_eq!(ask(&mut c, "sceAtracGetChannel", 1), (0, vec![1]));
        for _ in 0..4 {
            let (result, samples, _) = decode(&mut c);
            assert_eq!(result, 0);
            // `decode` reads two sides.
            let size = samples.len() / 2 * sides as usize;
            heard.extend_from_slice(&samples[..size]);
        }
    }
    let [both, one] = heard;
    let (both, one) = (both.as_chunks::<4>().0, one.as_chunks::<2>().0);
    assert_eq!(both.len(), one.len());
    assert!(one.iter().any(|sample| *sample != [0; 2]));
    for (both, one) in both.iter().zip(one) {
        assert_eq!((&both[..2], &both[2..]), (&one[..], &one[..]));
    }
}

#[test]
fn a_song_with_two_sides_cannot_be_heard_as_one() {
    let mut c = idle_console();
    c.write_bytes(FILE, SONG);
    let arguments = [FILE, SONG.len() as u32];
    let new = call(&mut c, "sceAtracSetMOutDataAndGetID", &arguments);
    assert_eq!(new, 0x8063_0019);
    assert_eq!(call(&mut c, "sceAtracReleaseAtracID", &[ID]), 0x8063_0005);
}

/// What `sceAtracReinit` gives, and how many pieces there are then in ATRAC3+ and ATRAC3.
#[test]
fn a_program_can_have_other_numbers_of_pieces() {
    for (normal, plus, result, places) in [
        (0, 0, 0, [0, 0]),
        (4, 1, 0, [1, 4]),
        (6, 0, 0, [0, 6]),
        (0, 6, 0x8000_0022, [3, 0]),
        (3, 2, 0x8000_0022, [2, 2]),
        (u32::MAX, u32::MAX, 0x8000_0022, [3, 0]),
    ] {
        let mut c = idle_console();
        assert_eq!(call(&mut c, "sceAtracReinit", &[normal, plus]), result);
        let count = |kind| {
            let ids = (0..7).map(|_| call(&mut c, "sceAtracGetAtracID", &[kind]));
            ids.filter(|id| *id < 6).count()
        };
        assert_eq!([0x1000, 0x1001].map(count), places);
        if places != [0, 0] {
            assert_eq!(call(&mut c, "sceAtracReinit", &[2, 2]), 0x8000_0021);
        }
    }
}

/// Decodes a block of the first piece in ATRAC3+: what the function gives, and the samples.
fn decode_plus(c: &mut Console) -> (u32, Vec<u8>) {
    let result = call(
        c,
        "sceAtracDecodeData",
        &[0, OUTPUT, WORDS, WORDS + 4, WORDS + 8],
    );
    let count = c.read_word(WORDS) as usize;
    (result, c.read_bytes(OUTPUT, 4 * count))
}

#[test]
fn songs_in_the_other_format_are_heard() {
    for piece in PIECES {
        let file = piece.file;
        let samples = piece.decode().0.into_iter().skip(368).flatten();
        let song: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
        let mut c = idle_console();
        // At once, and piece by piece with a state in between.
        c.write_bytes(FILE, file);
        let id = call(
            &mut c,
            "sceAtracSetDataAndGetID",
            &[FILE, file.len() as u32],
        );
        assert_eq!(id, 0);
        let mut heard = Vec::new();
        while heard.len() < song.len() {
            let (result, more) = decode_plus(&mut c);
            assert_eq!(result, 0);
            heard.extend(more);
        }
        assert!(heard == song);

        // One block before is enough to go on elsewhere here. In other streams, some blocks
        // after that can differ a little, as they do in FFmpeg.
        let sample = 5 * 2048 + 100;
        assert_eq!(
            call(&mut c, "sceAtracResetPlayPosition", &[0, sample, 0, 0]),
            0
        );
        let at = 4 * sample as usize;
        let first = decode_plus(&mut c).1.len();
        let more = decode_plus(&mut c).1;
        assert!(more == song[at + first..][..more.len()]);
        assert_eq!(call(&mut c, "sceAtracReleaseAtracID", &[0]), 0);

        c.write_bytes(BUFFER, &file[..0x1000]);
        let arguments = [BUFFER, 0x1000, 0x1000];
        call(&mut c, "sceAtracSetHalfwayBufferAndGetID", &arguments);
        let mut heard = Vec::new();
        while heard.len() < song.len() {
            let mut state = vec![0; c.state_size()];
            assert!(c.save_state(&mut state));
            c = idle_console();
            assert!(c.load_state(&state));
            for _ in 0..2 {
                let words = [0, WORDS, WORDS + 4, WORDS + 8];
                call(&mut c, "sceAtracGetStreamDataInfo", &words);
                let [to, count, from] = [0, 4, 8].map(|i| c.read_word(WORDS + i));
                c.write_bytes(to, &file[from as usize..][..count as usize]);
                call(&mut c, "sceAtracAddStreamData", &[0, count]);
            }
            let (result, more) = decode_plus(&mut c);
            assert_eq!(result, 0);
            heard.extend(more);
        }
        assert!(heard == song);
    }
}

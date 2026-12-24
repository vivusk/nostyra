//! What is heard: the voices, the reverb, and sound from the disc. It must not matter who
//! listens, or how often a state is saved and loaded.

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use crate::cdrom_tests::Bench;
use crate::console::Console;
use crate::envelope::scale;
use crate::interrupts::line;
use crate::spu::SAMPLE_TIME;
use crate::test_disc::{DATA, MIXED};
use crate::test_programs::{bare_console, for_each_seed, state, Random};
use crate::voice::SOUND_RAM;

const SPU: u32 = 0x1F80_1C00;
const KEY_ON: u32 = 0x188;
const ENDED: u32 = 0x19C;
const CONTROL: u32 = 0x1AA;
/// Everything on, with reverb for the disc.
const LOUD: u16 = 0xC085;
/// The largest of the usual settings for the reverb, from the documentation.
pub(crate) const HALL: [u16; 32] = [
    0x01A5, 0x0139, 0x6000, 0x5000, 0x4C00, 0xB800, 0xBC00, 0xC000, 0x6000, 0x5C00, 0x15BA, 0x11BB,
    0x14C2, 0x10BD, 0x11BC, 0x0DC1, 0x11C0, 0x0DC3, 0x0DC0, 0x09C1, 0x0BC4, 0x07C1, 0x0A00, 0x06CD,
    0x09C2, 0x05C1, 0x05C0, 0x041A, 0x0274, 0x013A, 0x8000, 0x8000,
];

pub(crate) fn write(console: &mut Console, register: u32, value: u16) {
    let now = console.clock;
    console.write_io(SPU + register, value.into(), 2, now);
}

fn read(console: &mut Console, register: u32) -> u16 {
    let now = console.clock;
    console.read_io(SPU + register, 2, now) as u16
}

/// Lets time pass and returns what was heard.
fn listen(console: &mut Console, samples: usize) -> Vec<i16> {
    console.audio.clear();
    console.clock += samples as u64 * SAMPLE_TIME;
    console.run_spu(console.clock);
    std::mem::take(&mut console.audio)
}

fn left(sound: &[i16]) -> Vec<i32> {
    sound.iter().step_by(2).map(|&s| s.into()).collect()
}

/// A block of samples that are all the same, before `shift`.
pub(crate) fn flat_block(
    console: &mut Console,
    address: usize,
    flags: u16,
    shift: u16,
    nibble: u16,
) {
    let at = address / 2;
    console.spu.ram[at] = flags << 8 | shift;
    console.spu.ram[at + 1..at + 8].fill(nibble * 0x1111);
}

/// Voice `n` at full volume, without a slow start, at 44100 Hz.
pub(crate) fn prepare(console: &mut Console, n: u32, address: u32) {
    for (register, value) in [
        (0, 0x3FFF),
        (2, 0x3FFF),
        (4, 0x1000),
        (6, (address / 8) as u16),
        (8, 0x000F),
        (0xA, 0x1FC0),
    ] {
        write(console, 0x10 * n + register, value);
    }
}

#[test]
fn a_voice_plays_its_blocks_and_repeats() {
    let mut console = bare_console();
    flat_block(&mut console, 0x1000, 4, 0, 7);
    flat_block(&mut console, 0x1010, 3, 1, 7);
    prepare(&mut console, 0, 0x1000);
    write(&mut console, KEY_ON, 1);
    let sound = left(&listen(&mut console, 28 * 6));
    // The first samples belong to the start. Then one block as loud as it gets, and one half
    // as loud, again and again.
    let near = |value: i32, wanted: i32| (value - wanted).abs() < 200;
    for block in 0..6 {
        let wanted = if block % 2 == 0 { 0x7000 } else { 0x3800 };
        for i in 14..28 {
            let value = sound[block * 28 + i];
            assert!(near(value, wanted), "{block} {i}: {value}");
        }
    }
    assert_eq!(read(&mut console, ENDED) & 1, 1);
    assert_eq!(read(&mut console, 0xE), 0x1000 / 8, "the place to repeat");
    write(&mut console, KEY_ON, 1);
    listen(&mut console, 2);
    assert_eq!(read(&mut console, ENDED) & 1, 0);

    // Without the mark to repeat it falls silent.
    flat_block(&mut console, 0x1010, 1, 1, 7);
    listen(&mut console, 80);
    assert!(listen(&mut console, 40).iter().all(|&s| s == 0));
    assert_eq!(read(&mut console, 0xC), 0);
}

#[test]
fn levels_change_as_fast_as_documented() {
    let level_after = |low: u16, high: u16, samples: usize| {
        let mut console = bare_console();
        flat_block(&mut console, 0x1000, 7, 0, 7);
        prepare(&mut console, 0, 0x1000);
        write(&mut console, 8, low);
        write(&mut console, 0xA, high);
        write(&mut console, KEY_ON, 1);
        listen(&mut console, samples);
        read(&mut console, 0xC)
    };
    // Up by 7 for every sample, and by 7 for every fourth one.
    assert_eq!(level_after(11 << 10 | 15, 0x1FC0, 100), 700);
    assert_eq!(level_after(13 << 10 | 15, 0x1FC0, 400), 700);
    // Four times as slow from 0x6000 on.
    let quick = level_after(0x8000 | 10 << 10 | 15, 0x1FC0, 1755);
    assert_eq!(quick, 1755 * 14);
    let slow = level_after(0x8000 | 10 << 10 | 15, 0x1FC0, 1755 + 100);
    assert_eq!(slow, 1756 * 14 + 49 * 7);
    // With all bits of the rate set nothing happens, now and after a minute.
    assert_eq!(level_after(15, 0x5FC0, 1000), 0x7FFF);
    assert_eq!(level_after(15, 0x5FC0, 60 * 44_100), 0x7FFF);
    // One less is slow, but it moves.
    let last = level_after(15, 0x5F80, 60 * 44_100);
    assert!((0x7E00..0x7F00).contains(&last), "{last:x}");
    // Down by half with every sample, to the first value that is low enough to stay.
    assert_eq!(level_after(0x0003, 0x1FC0, 3000), 0x1FFF);
}

/// A sound that is over is silent at once, even if it was still getting louder. It does not
/// matter how many samples are worked out together.
#[test]
fn a_voice_that_ended_while_rising_stays_silent() {
    for (low, high) in [(0x1C0F, 0x1FC0), (0x000F, 0x0C00), (0x000F, 0x1FC0)] {
        let sounds = [1, 32].map(|step| {
            let mut console = bare_console();
            flat_block(&mut console, 0x1000, 4, 0, 7);
            flat_block(&mut console, 0x1010, 1, 0, 7);
            prepare(&mut console, 0, 0x1000);
            write(&mut console, 8, low);
            write(&mut console, 0xA, high);
            write(&mut console, KEY_ON, 1);
            let mut sound = Vec::new();
            for _ in 0..192 / step {
                sound.extend(listen(&mut console, step));
            }
            assert_eq!(read(&mut console, ENDED) & 1, 1);
            assert_eq!(read(&mut console, 0xC), 0, "{low:x}, {high:x}, {step}");
            left(&sound)
        });
        assert!(sounds[0][10..56].iter().all(|&s| s != 0));
        assert!(sounds[0][60..].iter().all(|&s| s == 0));
        assert!(sounds[0] == sounds[1], "{low:x}, {high:x}");
    }
}

#[test]
fn recording_interrupts_only_if_memory_is_set_up_for_it() {
    for (kind, interrupts) in [(0, 0), (4, 1), (8, 1), (0xC, 1), (2, 0)] {
        let mut console = bare_console();
        // Voices read elsewhere.
        flat_block(&mut console, 0x1000, 7, 0, 0);
        for n in 0..24 {
            prepare(&mut console, n, 0x1000);
        }
        write(&mut console, KEY_ON, 0xFFFF);
        write(&mut console, KEY_ON + 2, 0xFF);
        listen(&mut console, 40);
        write(&mut console, 0x1AC, kind);
        write(&mut console, 0x1A4, 0x80 / 8);
        write(&mut console, CONTROL, 0xC040);
        listen(&mut console, 0x400);
        let raised = console.interrupts.status >> line::SPU & 1;
        assert_eq!(raised, interrupts, "{kind}");
    }
}

#[test]
fn touching_the_watched_place_interrupts() {
    let mut console = bare_console();
    flat_block(&mut console, 0x1000, 0, 0, 1);
    flat_block(&mut console, 0x1010, 0, 0, 1);
    flat_block(&mut console, 0x1020, 7, 0, 1);
    prepare(&mut console, 5, 0x1000);
    write(&mut console, 0x1A4, 0x1020 / 8);
    write(&mut console, CONTROL, 0xC040);
    write(&mut console, KEY_ON, 1 << 5);
    console.schedule();
    let start = console.clock;
    while console.interrupts.status >> line::SPU & 1 == 0 {
        assert!(console.next_event < start + 100 * SAMPLE_TIME, "too late");
        console.clock = console.next_event;
        console.catch_up(console.clock);
    }
    // Two blocks later, and the look at it may be a little late.
    let samples = (console.clock - start) / SAMPLE_TIME;
    assert!((55..66).contains(&samples), "{samples}");
    assert_eq!(read(&mut console, 0x1AE) & 0x40, 0x40);
    console.interrupts.status = 0;
    write(&mut console, CONTROL, 0xC000);
    assert_eq!(read(&mut console, 0x1AE) & 0x40, 0);
    // Transfers count, too.
    write(&mut console, 0x1A4, 0x3000 / 8);
    write(&mut console, CONTROL, 0xC050);
    write(&mut console, 0x1A6, 0x3000 / 8);
    write(&mut console, 0x1A8, 0x1234);
    assert_eq!(console.interrupts.status >> line::SPU & 1, 1);
}

#[test]
fn memory_is_filled_by_hand_and_by_dma() {
    let mut console = bare_console();
    write(&mut console, 0x1A6, 0x2000 / 8);
    for i in 0..32 {
        write(&mut console, 0x1A8, 0x100 + i);
    }
    assert_eq!(console.spu.ram[0x1000], 0);
    write(&mut console, CONTROL, 0xC010);
    assert_eq!(read(&mut console, 0x1AE) & 0x410, 0x410, "busy");
    listen(&mut console, 4);
    assert_eq!(read(&mut console, 0x1AE) & 0x410, 0x10);
    assert!((0..32).all(|i| console.spu.ram[0x1000 + i] == 0x100 + i as u16));

    for i in 0..64 {
        console.poke32(0x8002_0000 + 4 * i, 0x5555_0000 + i);
    }
    let now = console.clock;
    console.write_io(0x1F80_10F0, 0x0888_8888, 4, now);
    let transfer = |console: &mut Console, base: u32, mode: u16, control: u32| {
        write(console, 0x1A6, 0x4000 / 8);
        let now = console.clock;
        console.write_io(0x1F80_10C0, base, 4, now);
        console.write_io(0x1F80_10C4, 0x4_0010, 4, now);
        console.write_io(0x1F80_10C8, control, 4, now);
        console.clock += 100_000;
        console.catch_up(console.clock);
        let is_waiting = console.read_dma(0x1F80_10C8) & 1 << 24 != 0;
        assert!(is_waiting, "nobody asked for it yet");
        write(console, CONTROL, 0xC000 | mode << 4);
        console.clock += 100_000;
        console.catch_up(console.clock);
        assert_eq!(console.read_dma(0x1F80_10C8) & 1 << 24, 0);
        write(console, CONTROL, 0xC000);
    };
    transfer(&mut console, 0x2_0000, 2, 0x0100_0201);
    transfer(&mut console, 0x3_0000, 3, 0x0100_0200);
    for i in 0..64 {
        assert_eq!(console.peek32(0x8003_0000 + 4 * i), 0x5555_0000 + i);
    }
}

#[test]
fn what_is_played_is_recorded() {
    let mut console = bare_console();
    flat_block(&mut console, 0x1000, 7, 0, 4);
    prepare(&mut console, 1, 0x1000);
    prepare(&mut console, 3, 0x1000);
    write(&mut console, KEY_ON, 1 << 1 | 1 << 3);
    listen(&mut console, 0x200);
    let ram = &console.spu.ram;
    let near = |at: usize| (0x3F00..0x4080).contains(&ram[at]);
    assert!((0x450..0x5F0).all(near), "voice 1");
    assert!((0x650..0x7F0).all(near), "voice 3");
    assert!(ram[..0x400].iter().all(|&s| s == 0), "no disc");
}

/// A click comes back after the time that the settings ask for.
#[test]
fn the_reverb_answers_in_time() {
    let mut console = bare_console();
    // "Delay" from the documentation: each side goes round once.
    let settings = [
        1, 1, 0x7FFF, 0x7FFF, 0, 0, 0, 0, 0, 0, 0x1FFF, 0x0FFF, 0x1005, 0x0005, 0, 0, 0x1005,
        0x0005, 0, 0, 0, 0, 0, 0, 0, 0, 0x1004, 0x1002, 0x0004, 0x0002, 0x8000, 0x8000,
    ];
    for (i, value) in settings.into_iter().enumerate() {
        write(&mut console, 0x1C0 + 2 * i as u32, value);
    }
    write(&mut console, 0x1A2, ((0x8_0000 - 0x1_8040) / 8) as u16);
    write(&mut console, 0x184, 0x7FFF);
    write(&mut console, 0x186, 0x7FFF);
    write(&mut console, CONTROL, LOUD);
    write(&mut console, 0x198, 1);
    flat_block(&mut console, 0x1000, 1, 0, 7);
    prepare(&mut console, 0, 0x1000);
    write(&mut console, KEY_ON, 1);
    let sound = left(&listen(&mut console, 40_000));
    let loudest = |from: usize, to: usize| {
        let level = |&at: &usize| sound[at].abs();
        (from..to).max_by_key(level).map(|at| (at, sound[at].abs()))
    };
    let (_, direct) = loudest(0, 40).unwrap();
    assert!(direct > 20_000, "{direct}");
    assert!(sound[60..32_000].iter().all(|&s| s.abs() < 200), "silence");
    let (at, level) = loudest(32_000, 40_000).unwrap();
    // 0x1FFF - 0x1005 steps of 4 samples, 8 for the filters, at half the rate; 38 for
    // changing it.
    let wanted = ((0x1FFF - 0x1005) * 4 + 8) * 2 + 38;
    assert!((wanted..wanted + 40).contains(&at), "{at}, not {wanted}");
    assert!(level > 15_000, "{level}");
}

#[test]
fn songs_are_played_to_the_sample() {
    let mut bench = Bench::new();
    write(&mut bench.console, CONTROL, 0xC001);
    bench.command(0xE, &[0]);
    bench.command(3, &[2]);
    let mut heard = Vec::new();
    for _ in 0..120 {
        bench.console.audio.clear();
        bench.console.run_frame();
        heard.extend_from_slice(&bench.console.audio);
    }
    // Track 2 starts behind its pause of 15 sectors, and the next track goes on without a gap.
    let apply = |sample: i16, volume: i32| scale(sample.into(), volume) as i16;
    let song: Vec<i16> = (DATA + 15..DATA + 100)
        .flat_map(|sector| bench.raw(sector))
        .collect::<Vec<u8>>()
        .as_chunks()
        .0
        .iter()
        .map(|&bytes| apply(apply(i16::from_le_bytes(bytes), 0x7FFF), 0x7FFE))
        .collect();
    let start = heard.iter().position(|&s| s != 0).unwrap() & !1;
    let offset = song.iter().position(|&s| s != 0).unwrap() & !1;
    let count = song.len().min(heard.len() - start) - offset;
    assert!(count > 80_000, "{count}");
    assert!(heard[start..start + count] == song[offset..offset + count]);
}

#[test]
fn compressed_sound_keeps_its_time() {
    let mut console = bare_console();
    write(&mut console, CONTROL, 0xC001);
    let mut sector = [0; 0x900];
    for group in sector.as_chunks_mut::<128>().0 {
        // Half as loud as possible, on both sides.
        group[..16].fill(1);
        group[16..].fill(0x77);
    }
    // Stereo and mono at 37800 Hz, mono at 18900 Hz: samples at 44100 Hz per sector.
    for (coding, length) in [(1, 2352), (0, 4704), (4, 9408)] {
        console.spu.cd.push_compressed(coding, &sector);
        assert_eq!(console.read_io(0x1F80_1800, 1, console.clock) & 4, 4);
        let sound = left(&listen(&mut console, length));
        // The filter lets nine tenths through.
        let near = |&s: &i32| (12_500..13_500).contains(&s);
        assert!(sound[40..].iter().all(near), "{coding}");
        let sound = left(&listen(&mut console, 200));
        assert_eq!(console.read_io(0x1F80_1800, 1, console.clock) & 4, 0);
        assert!(near(&sound[2]) && sound[60..].iter().all(|&s| s == 0));
    }
    // Left goes to the right, and only there; then nothing goes anywhere.
    for (volumes, wanted) in [([0, 0x80, 0, 0], [false, true]), ([0; 4], [false; 2])] {
        for ((bank, register), volume) in [(2, 2), (2, 3), (3, 1), (3, 2)].into_iter().zip(volumes)
        {
            let now = console.clock;
            console.write_io(0x1F80_1800, bank, 1, now);
            console.write_io(0x1F80_1800 + register, volume, 1, now);
        }
        console.write_io(0x1F80_1800, 3, 1, console.clock);
        console.write_io(0x1F80_1803, 0x20, 1, console.clock);
        console.spu.cd.push_compressed(1, &sector);
        let sound = listen(&mut console, 2352 + 200);
        assert_eq!([sound[2000] != 0, sound[2001] != 0], wanted);
    }
}

/// Programs wait for the end of a stream by looking at this flag.
#[test]
fn the_decoder_is_busy_until_the_last_sample() {
    for (coding, length) in [(1, 2352), (0, 4704), (4, 9408), (5, 4704)] {
        let mut console = bare_console();
        listen(&mut console, 1);
        let is_busy = |console: &mut Console| {
            let now = console.clock;
            console.read_io(0x1F80_1800, 1, now) & 4 != 0
        };
        // Each sector comes when the one before is over.
        for sector in 0..3 {
            console.spu.cd.push_compressed(coding, &[0x11; 0x900]);
            for sample in 0..length {
                assert!(is_busy(&mut console), "{coding}: {sector}, {sample}");
                listen(&mut console, 1);
            }
        }
        assert!(is_busy(&mut console), "{coding}: the last sample");
        listen(&mut console, 1);
        assert!(!is_busy(&mut console), "{coding}: over");
    }
}

#[derive(Clone, Copy, Debug)]
enum Disc {
    Songs,
    Compressed,
}

/// Everything at once: 24 voices, noise, sweeps, reverb, interrupts, and the disc.
fn orchestra(seed: u64, disc: Disc) -> Console {
    let mut random = Random(seed + 5);
    let mut bench = Bench::new();
    for (register, value) in (0..).zip(HALL) {
        write(&mut bench.console, 0x1C0 + 2 * register, value);
    }
    write(&mut bench.console, 0x1A2, ((0x8_0000 - 0xADE0) / 8) as u16);
    write(&mut bench.console, 0x184, 0x4000);
    write(&mut bench.console, 0x186, 0x5000);
    let ram = &mut bench.console.spu.ram;
    for block in ram[0x800..SOUND_RAM - 0x8000].as_chunks_mut::<8>().0 {
        block.fill_with(|| random.next() as u16);
        // Quiet ones that repeat now and then.
        let flags = [0, 0, 0, 4, 3][random.below(5) as usize];
        let filter = random.below(5) as u16;
        block[0] = flags << 8 | filter << 4 | (3 + random.below(9) as u16);
    }
    for register in [0x190, 0x194, 0x198, 0x19A] {
        write(&mut bench.console, register, random.next() as u16);
    }
    write(
        &mut bench.console,
        0x1A4,
        0x200 + random.below(0x400) as u16,
    );
    write(&mut bench.console, CONTROL, LOUD | 0x2A40);
    let (mode, start) = match disc {
        Disc::Songs => (0, DATA + 40),
        Disc::Compressed => (0xC8, MIXED - 8),
    };
    bench.command(0xE, &[mode]);
    bench.command(0xD, &[1, 0]);
    bench.go_to(start);
    bench.command(if mode == 0 { 3 } else { 6 }, &[]);
    bench.console.interrupts.status = 0;
    play_on(&mut bench.console, &mut random);
    bench.console.audio.clear();
    bench.console
}

/// Notes start and end, and settings change.
fn play_on(console: &mut Console, random: &mut Random) {
    for _ in 0..4 {
        let voice = 0x10 * random.below(24);
        for (register, value) in [
            (0, random.next() & 0x1FFF | (random.below(4) / 3) << 15),
            (2, random.next() & 0x1FFF),
            (4, random.below(0x3000)),
            (6, 0x200 + random.below(0xC000)),
            (8, random.next() & 0x9FFF),
            (0xA, random.next() & 0xDFFF),
        ] {
            write(console, voice + register, value as u16);
        }
        write(console, KEY_ON + random.below(2) * 2, random.next() as u16);
        write(console, KEY_ON + 4, random.next() as u16 & 0x1111);
    }
}

const LISTENING: Outputs = Outputs {
    video: false,
    audio: true,
};

fn frame(console: &mut Console, seed: u64, outputs: Outputs) -> Vec<i16> {
    console.is_audible = outputs.audio;
    if seed.is_multiple_of(4) {
        play_on(console, &mut Random(seed));
    }
    console.step(&Input::NONE, outputs);
    std::mem::take(console.audio())
}

/// The sound of both kinds of disc, and that there is any.
fn for_each_orchestra(test: impl Fn(u64, Disc, Vec<Vec<i16>>) + Sync) {
    for_each_seed(|seed| {
        for disc in [Disc::Songs, Disc::Compressed] {
            let mut console = orchestra(seed, disc);
            let plain: Vec<_> = (0..40)
                .map(|i| {
                    let from_disc = console.spu.cd.has_samples();
                    let sound = frame(&mut console, i, LISTENING);
                    assert!(i < 25 || from_disc, "{seed} {disc:?} {i}: no disc");
                    sound
                })
                .collect();
            let silent = plain[25..]
                .iter()
                .position(|sound| sound.iter().all(|&s| s == 0));
            assert_eq!(silent, None, "{seed} {disc:?}");
            test(seed, disc, plain);
        }
    });
}

#[test]
fn a_state_in_every_frame_changes_no_sample() {
    for_each_orchestra(|seed, disc, plain| {
        let mut console = orchestra(seed, disc);
        let mut other = orchestra(seed + 1, Disc::Songs);
        for (i, plain) in (0..).zip(&plain) {
            assert!(frame(&mut console, i, LISTENING) == *plain, "{disc:?} {i}");
            let saved = state(&mut console);
            // Into a console that has done something else.
            assert!(other.load_state(&saved));
            std::mem::swap(&mut console, &mut other);
        }
    });
}

#[test]
fn running_ahead_changes_no_sample() {
    const SILENT: Outputs = Outputs {
        video: false,
        audio: false,
    };
    for_each_orchestra(|seed, disc, plain| {
        let mut console = orchestra(seed, disc);
        for i in 0..plain.len() - 2 {
            let i = i as u64;
            assert!(frame(&mut console, i, SILENT).is_empty());
            let saved = state(&mut console);
            frame(&mut console, i + 1, SILENT);
            let ahead = frame(&mut console, i + 2, LISTENING);
            assert!(ahead == plain[i as usize + 2], "{disc:?} {i}");
            assert!(console.load_state(&saved));
        }
    });
}

#[test]
fn it_makes_no_difference_who_looks_or_listens() {
    for_each_orchestra(|seed, disc, _| {
        let mut consoles = [0, 1, 2, 3].map(|_| orchestra(seed, disc));
        for i in 0..30 {
            for (n, console) in consoles.iter_mut().enumerate() {
                let outputs = Outputs {
                    video: n & 1 != 0,
                    audio: n & 2 != 0,
                };
                frame(console, i, outputs);
            }
        }
        let [first, others @ ..] = consoles.each_mut().map(state);
        assert!(others.iter().all(|other| *other == first), "{disc:?}");
    });
}

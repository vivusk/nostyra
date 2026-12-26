//! The mixer and the channels, with calls as a program makes them. What is expected was seen on
//! PPSSPP with the same calls, unless something else is said.

use super::super::dialog_tests::call;
use super::*;
use nostyra_core_kit::SavedState;

const CORE: u32 = 0x0890_0000;
const SAMPLES: u32 = 0x0891_0000;
const TO: u32 = 0x0892_0000;
const GRAIN: usize = 256;

fn ready() -> Console {
    let mut c = super::super::idle_console();
    let grain = GRAIN as u32;
    assert_eq!(
        call(&mut c, "__sceSasInit", &[CORE, grain, 32, 0, 44_100]),
        0
    );
    c
}

fn do_all(c: &mut Console, calls: &[(&str, &[u32])]) {
    for (name, arguments) in calls {
        assert_eq!(call(c, name, &[&[CORE], *arguments].concat()), 0, "{name}");
    }
}

/// A voice that is as loud as it can be from its second sample on.
const LOUD: [(&str, &[u32]); 3] = [
    ("__sceSasSetVolume", &[0, 0x1000, 0x800, 0x1000, 0x1000]),
    ("__sceSasSetADSRmode", &[0, 15, 0, 1, 0, 1]),
    ("__sceSasSetADSR", &[0, 15, 0x4000_0000, 0, 0, 0x1000_0000]),
];

fn halves(c: &mut Console, at: u32, count: usize) -> Vec<i16> {
    let bytes = c.read_bytes(at, 2 * count);
    let halves = bytes.as_chunks().0.iter();
    halves.map(|&bytes| i16::from_le_bytes(bytes)).collect()
}

/// The left and the right side of the next samples.
fn mixed(c: &mut Console, times: usize) -> [Vec<i16>; 2] {
    let mut all = Vec::new();
    for _ in 0..times {
        assert_eq!(call(c, "__sceSasCore", &[CORE, TO]), 0);
        all.extend(halves(c, TO, 2 * GRAIN));
    }
    [0, 1].map(|side| all.iter().skip(side).step_by(2).copied().collect())
}

fn write(c: &mut Console, samples: impl Iterator<Item = i16>) {
    let bytes: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
    c.write_bytes(SAMPLES, &bytes);
}

#[test]
fn plain_samples_come_out_as_they_are() {
    let mut c = ready();
    let sample = |i: usize| (i * 50) as i16 - 6000;
    write(&mut c, (0..200).map(sample));
    do_all(&mut c, &LOUD);
    do_all(
        &mut c,
        &[("__sceSasSetVoicePCM", &[0, SAMPLES, 200, u32::MAX])],
    );
    do_all(&mut c, &[("__sceSasSetKeyOn", &[0])]);
    assert_eq!(call(&mut c, "__sceSasGetEndFlag", &[CORE]), 0xFFFF_FFFE);
    let [left, right] = mixed(&mut c, 1);
    assert!(left[..33].iter().all(|&sample| sample == 0));
    for i in 1..200 {
        let sides = [left[32 + i], right[32 + i]];
        assert_eq!(sides, [sample(i), sample(i) >> 1]);
    }
    assert!(left[32 + 200..].iter().all(|&sample| sample == 0));
    assert_eq!(call(&mut c, "__sceSasGetEndFlag", &[CORE]), u32::MAX);
}

/// Compressed blocks without a prediction hold the upper bits of samples.
#[test]
fn compressed_samples_end_and_repeat() {
    let block = |flags: u8, value: u8| [&[0, flags][..], &[value | value << 4; 14]].concat();
    for (flags, repeats, expected) in [
        // The third block is where it ends, or goes back to the second one.
        ([0, 6, 7, 0], 0, &[1, 2, 0, 0, 0, 0][..]),
        ([0, 6, 3, 0], 0, &[1, 2, 3, 4, 0, 0]),
        ([0, 6, 3, 0], 1, &[1, 2, 3, 2, 3, 2]),
        ([0, 0, 3, 0], 1, &[1, 2, 3, 1, 2, 3]),
    ] {
        let mut c = ready();
        let blocks = flags
            .iter()
            .zip(1..)
            .flat_map(|(&flags, value)| block(flags, value));
        c.write_bytes(SAMPLES, &blocks.collect::<Vec<u8>>());
        do_all(&mut c, &LOUD);
        do_all(&mut c, &[("__sceSasSetVoice", &[0, SAMPLES, 64, repeats])]);
        do_all(&mut c, &[("__sceSasSetKeyOn", &[0])]);
        let [left, _] = mixed(&mut c, 1);
        for (i, value) in expected.iter().enumerate() {
            let part = &left[33 + 28 * i..32 + 28 * (i + 1)];
            assert!(
                part.iter().all(|&sample| sample == value << 12),
                "{flags:?} {i}"
            );
        }
        let is_over = call(&mut c, "__sceSasGetEndFlag", &[CORE]) & 1;
        assert_eq!(is_over, 1 - repeats);
    }
}

#[test]
fn a_voice_goes_through_its_phases() {
    let mut c = ready();
    write(&mut c, std::iter::repeat_n(0x4000, 64));
    do_all(&mut c, &[("__sceSasSetVoicePCM", &[0, SAMPLES, 64, 0])]);
    do_all(&mut c, &[("__sceSasSetSimpleADSR", &[0, 0x20FF, 0x1FC9])]);
    do_all(&mut c, &[("__sceSasSetKeyOn", &[0])]);
    assert_eq!(call(&mut c, "__sceSasGetEnvelopeHeight", &[CORE, 0]), 0);
    let mut heights = Vec::new();
    for _ in 0..3 {
        mixed(&mut c, 1);
        heights.push(call(&mut c, "__sceSasGetEnvelopeHeight", &[CORE, 0]));
    }
    // It rises by 7 << 26 >> 8 for each sample, and stays there after one step of the decay.
    let top = 0x4000_0000 - 0x4000;
    assert_eq!(
        heights,
        [(256 - 32) * (7 << 18), (512 - 32) * (7 << 18), top]
    );
    // A pause stops everything.
    do_all(&mut c, &[("__sceSasSetPause", &[1, 1])]);
    assert_eq!(mixed(&mut c, 1)[0], [0; GRAIN]);
    assert_eq!(call(&mut c, "__sceSasSetKeyOff", &[CORE, 0]), 0x8042_0016);
    do_all(&mut c, &[("__sceSasSetPause", &[1, 0])]);
    // And it goes down by 0x1000_0000 >> 9 until it is over.
    do_all(&mut c, &[("__sceSasSetKeyOff", &[0])]);
    mixed(&mut c, 1);
    let height = call(&mut c, "__sceSasGetEnvelopeHeight", &[CORE, 0]);
    assert_eq!(height, top - 256 * (0x1000_0000 >> 9));
    mixed(&mut c, 8);
    assert_eq!(call(&mut c, "__sceSasGetEndFlag", &[CORE]), u32::MAX);
}

#[test]
fn what_is_there_is_added_at_a_volume() {
    let mut c = ready();
    write(&mut c, std::iter::repeat_n(1000, 64));
    do_all(&mut c, &LOUD);
    do_all(&mut c, &[("__sceSasSetVoicePCM", &[0, SAMPLES, 64, 0])]);
    do_all(&mut c, &[("__sceSasSetKeyOn", &[0])]);
    let there: Vec<u8> = (0..2 * GRAIN)
        .flat_map(|_| 32_000_i16.to_le_bytes())
        .collect();
    c.write_bytes(TO, &there);
    do_all(&mut c, &[("__sceSasCoreWithMix", &[TO, 0x1000, 0x800])]);
    let mixed = halves(&mut c, TO, 2 * GRAIN);
    assert_eq!(mixed[..2], [32_000, 16_000]);
    assert_eq!(mixed[2 * GRAIN - 2..], [0x7FFF, 16_500]);
}

#[test]
fn wrong_arguments_are_refused() {
    let mut c = ready();
    for (name, arguments, expected) in [
        ("__sceSasInit", &[CORE, 100, 32, 0, 44_100][..], 0x8042_0001),
        ("__sceSasInit", &[CORE, 256, 33, 0, 44_100], 0x8042_0002),
        ("__sceSasInit", &[CORE, 256, 32, 2, 44_100], 0x8042_0003),
        ("__sceSasInit", &[CORE, 256, 32, 0, 48_000], 0x8042_0004),
        ("__sceSasInit", &[CORE + 4, 256, 32, 0, 44_100], 0x8042_0005),
        ("__sceSasSetKeyOn", &[CORE, 32], 0x8042_0010),
        ("__sceSasSetPitch", &[CORE, 0, 0x4001], 0x8042_0012),
        ("__sceSasSetVoice", &[CORE, 0, SAMPLES, 17, 0], 0x8042_0014),
        ("__sceSasSetKeyOff", &[CORE, 0], 0x8042_0016),
        ("__sceSasRevType", &[CORE, 9], 0x8042_0020),
        ("__sceSasRevEVOL", &[CORE, 0x1001, 0], 0x8042_0023),
    ] {
        assert_eq!(call(&mut c, name, arguments), expected, "{name}");
    }
}

fn sum(samples: &[Vec<i16>; 2]) -> u64 {
    let all = samples.iter().flatten();
    all.fold(0xCBF2_9CE4_8422_2325, |sum, &sample| {
        (sum ^ u64::from(sample as u16)).wrapping_mul(0x100_0000_01B3)
    })
}

/// The same on all computers, and through a state. The sums are our own.
#[test]
fn echoes_are_the_same_everywhere() {
    let mut sums = Vec::new();
    for kind in 0..9 {
        let begin = || {
            let mut c = ready();
            write(&mut c, (0..64).map(|i| (20_000 - i * 5_000).max(0) as i16));
            do_all(&mut c, &LOUD);
            do_all(
                &mut c,
                &[
                    ("__sceSasRevType", &[kind]),
                    ("__sceSasRevParam", &[40, 60]),
                    ("__sceSasRevVON", &[1, 1]),
                    ("__sceSasRevEVOL", &[0x1000, 0xC00]),
                    ("__sceSasSetVoicePCM", &[0, SAMPLES, 64, u32::MAX]),
                    ("__sceSasSetPitch", &[0, 0xB37]),
                    ("__sceSasSetKeyOn", &[0]),
                ],
            );
            c
        };
        let mut c = begin();
        let whole = mixed(&mut c, 8);
        assert!(whole[0][600..].iter().any(|&sample| sample != 0), "{kind}");
        let mut c = begin();
        let first = mixed(&mut c, 3);
        let mut state = vec![0; c.state_size()];
        assert!(c.save_state(&mut state));
        let mut other = begin();
        mixed(&mut other, 1);
        assert!(other.load_state(&state));
        let rest = mixed(&mut other, 5);
        for side in 0..2 {
            assert_eq!([&first[side][..], &rest[side]].concat(), whole[side]);
        }
        sums.push(sum(&whole));
    }
    let all = sums
        .iter()
        .fold(0, |all: u64, sum| all.rotate_left(7) ^ sum);
    assert_eq!(all, 0xCE6D_0150_A646_CC64, "{all:#018X}");
}

/// Whatever a program or a damaged state says, it ends without harm.
#[test]
fn random_calls_do_no_harm() {
    let mut random = 77_u32;
    let mut random = move || {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        random
    };
    let edges = [
        0,
        1,
        6,
        15,
        31,
        32,
        0x7F,
        256,
        0x1000,
        0x4000,
        0x7FFF_FFFF,
        0x8000_0000,
        u32::MAX,
    ];
    let names = [
        "__sceSasSetVoice",
        "__sceSasSetVoicePCM",
        "__sceSasSetVolume",
        "__sceSasSetPitch",
        "__sceSasSetADSR",
        "__sceSasSetADSRmode",
        "__sceSasSetSimpleADSR",
        "__sceSasSetSL",
        "__sceSasSetKeyOn",
        "__sceSasSetKeyOff",
        "__sceSasSetPause",
        "__sceSasRevType",
        "__sceSasRevParam",
        "__sceSasRevEVOL",
        "__sceSasRevVON",
        "__sceSasSetGrain",
        "__sceSasSetOutputmode",
    ];
    let mut c = ready();
    c.write_bytes(
        SAMPLES,
        &(0..4096).map(|_| random() as u8).collect::<Vec<u8>>(),
    );
    for round in 0..6000 {
        let mut arguments = [CORE, random() % 4, 0, 0, 0, 0, 0];
        for argument in &mut arguments[2..] {
            *argument = match random() % 4 {
                0 => random(),
                1 => SAMPLES + random() % 4096,
                2 => random() % 128 * 16,
                _ => edges[random() as usize % edges.len()],
            };
        }
        call(&mut c, names[random() as usize % names.len()], &arguments);
        if round % 3 == 0 {
            call(&mut c, "__sceSasCore", &[CORE, TO]);
        }
        if round % 200 == 0 {
            // Voices as no program can make them.
            for voice in &mut c.kernel.mixer.voices {
                voice.pitch = random();
                voice.volume = [0; 4].map(|_| random() as i32);
                voice.rates = [0; 4].map(|_| random());
                voice.curves = [0; 4].map(|_| random() as u8);
                (voice.address, voice.size, voice.repeat) = (random(), random(), random());
            }
            for channel in &mut c.kernel.channels {
                (channel.is_reserved, channel.rate, channel.length) = (true, random(), random());
            }
            let mut state = vec![0; c.state_size()];
            assert!(c.save_state(&mut state));
            assert!(c.load_state(&state));
            for channel in 0..9 {
                call(&mut c, "sceAudioOutput", &[channel, 0x8000, SAMPLES]);
            }
        }
    }
}

/// What two channels play is heard at once, at the time when they were asked for it.
#[test]
fn channels_are_heard_together() {
    let mut c = super::super::idle_console();
    write(&mut c, std::iter::repeat_n(8000, 2 * 1024));
    for volume in [0x8000, 0x2000] {
        let channel = call(&mut c, "sceAudioChReserve", &[u32::MAX, 1024, 0]);
        assert_eq!(
            call(&mut c, "sceAudioOutput", &[channel, volume, SAMPLES]),
            1024
        );
        assert_eq!(
            call(&mut c, "sceAudioOutput", &[channel, volume, SAMPLES]),
            0x8026_0002
        );
    }
    let mut heard = Vec::new();
    for _ in 0..3 {
        c.run_picture(false);
        heard.extend_from_slice(&c.audio);
    }
    // The second one is asked for a moment later.
    let count = |level| heard.iter().filter(|&&sample| sample == level).count();
    assert!((2 * 1022..=2 * 1024).contains(&count(10_000)));
    assert!(count(8000) <= 4 && count(2000) <= 4);
    assert_eq!(heard.len(), [0, 2000, 8000, 10_000].map(count).iter().sum());
    // A picture has 735.7 pairs, one more or less.
    assert!((2 * 3 * 735..=2 * 3 * 736).contains(&heard.len()));
}

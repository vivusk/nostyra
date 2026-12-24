//! The sound chip on its own.

use super::noise::shifted;
use super::*;

const SECOND: u64 = 4_194_304;

/// Switched on, both sides at full volume, all channels everywhere.
fn chip(model: Model) -> Sound {
    let mut sound = Sound::new(model);
    for (register, value) in [(NR52, 0x80), (NR50, 0x77), (NR51, 0xFF)] {
        sound.write(register, value, 0);
    }
    sound
}

/// Left samples of `clocks` from `start`, in pieces of about a frame.
fn play(sound: &mut Sound, start: u64, clocks: u64) -> Vec<i16> {
    let mut at = start;
    while at < start + clocks {
        at = (at + 70_224).min(start + clocks);
        sound.finish(at);
    }
    sound.samples().drain(..).step_by(2).collect()
}

fn periods(samples: &[i16]) -> usize {
    let rises = samples.windows(2).filter(|w| w[0] < 0 && w[1] >= 0);
    rises.count()
}

fn is_playing(sound: &mut Sound, channel: u8, clock: u64) -> bool {
    sound.read(NR52, clock) >> channel & 1 != 0
}

#[test]
fn noise_steps_taken_at_once_are_the_same_as_one_by_one() {
    for short in [false, true] {
        for bits in 0..0x8000u16 {
            let mut single = bits;
            for steps in 1..=6 {
                let new = (single ^ single >> 1) & 1;
                single = single >> 1 | new << 14;
                if short {
                    single = single & !0x40 | new << 6;
                }
                assert_eq!(shifted(bits, steps, short), single, "{bits:#x}, {steps}");
            }
        }
    }
}

#[test]
fn tones_have_the_right_pitch_and_rate() {
    // 131072 / (2048 - 1750) = 440 Hz, and half of that from the wave channel.
    let mut sound = chip(Model::GameBoy);
    for (register, value) in [(0x11, 0x80), (0x12, 0xF0), (0x13, 0xD6), (0x14, 0x86)] {
        sound.write(register, value, 0);
    }
    let samples = play(&mut sound, 0, SECOND);
    assert_eq!(samples.len(), SAMPLE_RATE as usize);
    assert!((438..=441).contains(&periods(&samples)));
    assert!(samples.iter().any(|s| s.unsigned_abs() > 1000));

    let mut sound = chip(Model::Color);
    for register in WAVE_RAM..0x40 {
        let value = if register < 0x38 { 0xFF } else { 0 };
        sound.write(register, value, 0);
    }
    for (register, value) in [(0x1A, 0x80), (0x1C, 0x20), (0x1D, 0xD6), (0x1E, 0x86)] {
        sound.write(register, value, 0);
    }
    let samples = play(&mut sound, 0, SECOND);
    assert!((218..=221).contains(&periods(&samples)));
}

#[test]
fn a_length_ends_the_channel() {
    for (channel, first) in [(0, 0x10), (1, 0x15), (2, 0x1A), (3, 0x1F)] {
        let mut sound = chip(Model::Color);
        // Two counts of 1/256 second.
        sound.write(first + 1, if channel == 2 { 254 } else { 62 }, 0);
        let (volume, value) = if channel == 2 { (0, 0x80) } else { (2, 0xF0) };
        sound.write(first + volume, value, 0);
        sound.write(first + 4, 0xC0, 0);
        assert!(is_playing(&mut sound, channel, 2 * TICK), "{channel}");
        assert!(!is_playing(&mut sound, channel, 4 * TICK), "{channel}");
    }
}

#[test]
fn the_sweep_ends_a_tone_that_gets_too_high() {
    let mut sound = chip(Model::GameBoy);
    // Up by half every 1/128 second, from 1000: 1500, then too high.
    for (register, value) in [(0x10, 0x11), (0x12, 0xF0), (0x13, 0xE8), (0x14, 0x83)] {
        sound.write(register, value, 0);
    }
    assert!(is_playing(&mut sound, 0, 0));
    assert!(!is_playing(&mut sound, 0, 16 * TICK));
}

#[test]
fn envelopes_fade_out() {
    let mut sound = chip(Model::GameBoy);
    for (register, value) in [(0x17, 0xF1), (0x18, 0), (0x19, 0x87)] {
        sound.write(register, value, 0);
    }
    let samples = play(&mut sound, 0, SECOND / 2);
    let loudest = |part: &[i16]| part.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    let tenth = samples.len() / 10;
    assert!(loudest(&samples[..tenth]) > 1000);
    assert!(loudest(&samples[9 * tenth..]) < 100);
}

#[test]
fn switched_off_registers_are_empty_and_locked() {
    let mut sound = chip(Model::Color);
    sound.write(0x12, 0xF3, 0);
    sound.write(WAVE_RAM, 0x5A, 0);
    sound.write(NR52, 0, 100);
    sound.write(0x12, 0xF3, 200);
    assert_eq!(sound.read(0x12, 300), 0);
    assert_eq!(sound.read(NR52, 300), 0x70);
    assert_eq!(sound.read(WAVE_RAM, 300), 0x5A, "is kept");
}

/// All channels busy: every register that a program can read stays the same.
#[test]
fn muting_changes_nothing_a_program_can_see() {
    let mut sounds = [chip(Model::Color), chip(Model::Color)];
    sounds[0].set_muted(true);
    let writes = [
        (0x10, 0x25),
        (0x11, 0x90),
        (0x12, 0xA3),
        (0x13, 0x30),
        (0x14, 0x86),
        (0x17, 0x5A),
        (0x18, 0x11),
        (0x19, 0xC5),
        (0x1A, 0x80),
        (0x1C, 0x40),
        (0x1D, 0x77),
        (0x1E, 0x87),
        (0x21, 0xF2),
        (0x22, 0x39),
        (0x23, 0x80),
    ];
    for round in 0..60u64 {
        for (register, value) in writes {
            let clock = round * 90_001;
            let value = if register & 7 == 3 {
                value ^ round as u8
            } else {
                value
            };
            sounds
                .iter_mut()
                .for_each(|s| s.write(register, value, clock));
        }
        for step in 0..30 {
            let clock = round * 90_001 + step * 2_999;
            let seen = sounds.each_mut().map(|sound| {
                sound.finish(clock);
                (sound.digital_outputs(clock), sound.read(NR52, clock))
            });
            assert_eq!(seen[0], seen[1], "round {round}, step {step}");
        }
    }
    assert!(sounds[0].samples().is_empty());
}

fn saved(sound: &mut Sound) -> Vec<u8> {
    let mut measure = StateCodec::measure(0, 1);
    sound.sync(&mut measure);
    let mut state = vec![0; measure.position()];
    sound.sync(&mut StateCodec::save(&mut state, 0, 1));
    state
}

/// What the owner does with a state.
fn restored(model: Model, state: &[u8], clock: u64) -> Sound {
    let mut sound = Sound::new(model);
    sound.sync(&mut StateCodec::load(state, 0, 1));
    sound.repair_times(clock);
    sound
}

/// The slowest settings have the longest timers; repairing must not cut those.
#[test]
fn states_come_back_the_same_at_every_pitch() {
    for value in 0..=0xFF {
        let mut sound = chip(Model::GameBoy);
        for first in [0x10, 0x15] {
            for (register, value) in [(2, 0xF0), (3, value), (4, 0x80 | value & 7)] {
                sound.write(first + register, value, 100);
            }
        }
        for (register, value) in [(0x1A, 0x80), (0x1C, 0x20), (0x1D, value), (0x1E, 0x80)] {
            sound.write(register, value, 100);
        }
        for (register, value) in [(0x21, 0xF0), (0x22, value), (0x23, 0x80)] {
            sound.write(register, value, 100);
        }
        for clock in [100, 5000] {
            sound.finish(clock);
            let state = saved(&mut sound);
            let mut other = restored(Model::GameBoy, &state, clock);
            assert!(saved(&mut other) == state, "{value:#x} at {clock}");
        }
    }
}

/// Garbage from a damaged file may sound like anything, but must not overflow or hang.
#[test]
fn damaged_states_are_survived() {
    let length = saved(&mut chip(Model::Color)).len();
    let mut seed = 7u32;
    for round in 0..2000u64 {
        let state: Vec<u8> = (0..length)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // Every other time mostly the largest values.
                (seed >> 24) as u8 | if round % 2 == 0 { 0 } else { 0xFC }
            })
            .collect();
        let model = [Model::GameBoy, Model::Color][round as usize / 2 % 2];
        let mut sound = restored(model, &state, SECOND);
        sound.set_muted(round % 8 >= 6);
        let mut clock = SECOND;
        for step in 0..12u8 {
            clock += 9000;
            sound.finish(clock);
            // Sweep upwards, then start the channels again with what is there.
            sound.write(0x10, 0x11 + step % 7, clock);
            for register in [0x14, 0x19, 0x1E, 0x23] {
                sound.write(register, 0x80 | step, clock);
            }
            sound.read(NR52, clock);
        }
    }
}

/// A second of the wave channel; `first` goes to its first register.
fn play_banks(first: u8) -> Vec<i16> {
    let mut sound = chip(Model::Advance);
    // The bank that is not chosen is open: first 1, which gets a square, then 0, silent.
    for (choice, value) in [(0x00, 0xF0), (0x40, 0x00)] {
        sound.write(0x1A, choice, 0);
        for register in WAVE_RAM..0x40 {
            let value = if register < 0x38 {
                value | value >> 4
            } else {
                0
            };
            sound.write(register, value, 0);
        }
    }
    for (register, value) in [(0x1A, first), (0x1C, 0x20), (0x1D, 0xD6), (0x1E, 0x86)] {
        sound.write(register, value, 0);
    }
    play(&mut sound, 0, SECOND)
}

#[test]
fn the_advance_plays_one_bank_or_both_in_turn() {
    let loudest = |samples: &[i16]| samples.iter().map(|s| s.unsigned_abs()).max();
    assert_eq!(loudest(&play_banks(0x80)), Some(0), "the silent bank");
    let one = play_banks(0xC0);
    assert!((218..=221).contains(&periods(&one)));
    // With the silent one in between, the wave is twice as long.
    for first in [0xA0, 0xE0] {
        assert!((109..=111).contains(&periods(&play_banks(first))));
    }
}

#[test]
fn programs_reach_the_bank_that_does_not_play() {
    let mut sound = chip(Model::Advance);
    sound.write(0x1A, 0x00, 0);
    sound.write(WAVE_RAM, 0x11, 0);
    sound.write(0x1A, 0x40, 0);
    sound.write(WAVE_RAM, 0x22, 0);
    assert_eq!(sound.read(WAVE_RAM, 0), 0x22);
    // The same while both play.
    for (register, value) in [(0x1A, 0xE0), (0x1C, 0x20), (0x1D, 0), (0x1E, 0x87)] {
        sound.write(register, value, 0);
    }
    for clock in (0..100_000).step_by(777) {
        assert_eq!(sound.read(WAVE_RAM, clock), 0x22, "at {clock}");
    }
    sound.write(0x1A, 0x80, 100_000);
    assert_eq!(sound.read(WAVE_RAM, 100_000), 0x11);
    assert_eq!(sound.read(0x1A, 100_000), 0x80);
    assert_eq!(
        sound.read(NR52, 100_000) & 0xF0,
        0x80,
        "no bits that are always set"
    );
}

#[test]
fn sample_channels_are_heard_on_their_side() {
    let mut sound = chip(Model::Advance);
    sound.set_mixer(4, [[16, 0], [0, 8]], 0);
    for i in 0..1000u64 {
        sound.set_direct(0, if i % 2 == 0 { 100 } else { -100 }, i * 400);
        sound.set_direct(1, if i % 4 < 2 { 100 } else { -100 }, i * 400);
    }
    sound.finish(400_000);
    let samples = std::mem::take(sound.samples());
    let [left, right] =
        [0, 1].map(|side| -> Vec<i16> { samples.iter().skip(side).step_by(2).copied().collect() });
    assert!((495..=505).contains(&periods(&left)));
    assert!((245..=255).contains(&periods(&right)));
    let peak = |samples: &[i16]| samples[3000..].iter().map(|s| i32::from(s.abs())).max();
    let [left, right] = [peak(&left), peak(&right)].map(|peak| peak.unwrap_or(0));
    assert!((left - 2 * right).abs() < left / 8, "{left} and {right}");
}

#[test]
fn a_state_of_the_advance_goes_on_the_same() {
    let make = || {
        let mut sound = chip(Model::Advance);
        sound.set_mixer(4, [[16, 16], [0, 8]], 0);
        for (register, value) in [(0x1A, 0xE0), (0x1C, 0x80), (0x1D, 7), (0x1E, 0x87)] {
            sound.write(register, value, 0);
        }
        sound.set_direct(0, 55, 10);
        sound
    };
    let all = |sound: &mut Sound, codec: &mut StateCodec<'_>| {
        sound.sync(codec);
        sound.sync_advance(codec);
    };
    for clock in (1000..20_000).step_by(911) {
        let mut sound = make();
        sound.finish(clock);
        let mut measure = StateCodec::measure(0, 1);
        all(&mut sound, &mut measure);
        let mut state = vec![0; measure.position()];
        all(&mut sound, &mut StateCodec::save(&mut state, 0, 1));
        let mut other = Sound::new(Model::Advance);
        all(&mut other, &mut StateCodec::load(&state, 0, 1));
        other.repair_times(clock);
        let ends = [&mut sound, &mut other].map(|sound| {
            sound.finish(clock + 50_000);
            let mut state = state.clone();
            all(sound, &mut StateCodec::save(&mut state, 0, 1));
            state
        });
        assert!(ends[0] == ends[1], "from {clock}");
    }
}

#[test]
fn wave_banks_keep_their_places_when_the_sound_is_switched_off() {
    // Bank 1 chosen, or bank 0 with both in turn and bank 1 just playing.
    for (choice, clocks) in [(0x40, 0), (0xA0, 40 * 32)] {
        let mut sound = chip(Model::Advance);
        sound.write(0x1A, 0, 0);
        sound.write(WAVE_RAM, 0x11, 0); // bank 1
        sound.write(0x1A, 0x40, 0);
        sound.write(WAVE_RAM, 0x22, 0); // bank 0
        sound.write(0x1A, 0, 0);
        for (register, value) in [(0x1A, choice), (0x1C, 0x20), (0x1D, 0xF0), (0x1E, 0x87)] {
            sound.write(register, value, 0);
        }
        sound.write(NR52, 0, clocks);
        sound.write(NR52, 0x80, clocks);
        assert_eq!(sound.read(WAVE_RAM, clocks), 0x11, "{choice:#x}");
        sound.write(0x1A, 0x40, clocks);
        assert_eq!(sound.read(WAVE_RAM, clocks), 0x22, "{choice:#x}");
    }
}

#[test]
fn a_change_at_a_wrong_time_costs_no_memory() {
    let mut sound = Sound::new_at(Model::Advance, SECOND);
    sound.set_mixer(1, [[16; 2]; 2], SECOND);
    sound.set_direct(0, 100, 0);
    sound.set_direct(1, 100, u64::MAX / 2);
    sound.finish(SECOND + 70_224);
    assert_eq!(sound.samples().len() / 2, 70_224 / 64);
}

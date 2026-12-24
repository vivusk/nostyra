use super::*;

/// Writes that start tones with all kinds of envelopes.
fn write_random(chip: &mut Ym2612, seed: &mut u32, now: i32, listening: bool) {
    let mut next = || {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *seed >> 12
    };
    let register = match next() % 8 {
        0 | 1 => 0x28,
        2 => 0x22 + (next() % 10) as u8,
        _ => 0x30 + (next() % 0x88) as u8,
    };
    let port = (next() & 2) as u8;
    let value = next() as u8;
    chip.write(
        if register < 0x30 { 0 } else { port },
        register,
        now,
        listening,
    );
    chip.write(port | 1, value, now, listening);
}

#[test]
fn listening_changes_nothing_that_the_program_sees() {
    let state = |chip: &mut Ym2612, now: i32| {
        chip.forget_sound();
        let mut buffer = vec![0; 4096];
        chip.sync(&mut StateCodec::save(&mut buffer, 0, 1), now);
        buffer
    };
    let (mut heard, mut muted) = (Ym2612::new(), Ym2612::new());
    let (mut seed, mut other) = (1, 1);
    for at in 1..20_000 {
        let now = at * 9_973 % 2_000_000;
        if now < 9_973 {
            heard.run(2_000_000, true);
            muted.run(2_000_000, false);
            heard.rebase(2_000_000);
            muted.rebase(2_000_000);
            assert!(state(&mut heard, 0) == state(&mut muted, 0), "at {at}");
            heard.samples.clear();
        }
        write_random(&mut heard, &mut seed, now, true);
        write_random(&mut muted, &mut other, now, false);
        assert_eq!(heard.status(now, true), muted.status(now, false));
    }
}

#[test]
fn working_in_pieces_gives_the_same_samples() {
    let play = |piece: i32| {
        let mut chip = Ym2612::new();
        let mut seed = 7;
        for at in 1..300 {
            write_random(&mut chip, &mut seed, at * 50_000, true);
            for part in 1..=50_000 / piece {
                chip.run(at * 50_000 + part * piece, true);
            }
        }
        chip.samples.truncate(14_000);
        chip.samples
    };
    let whole = play(50_000);
    assert!(whole.iter().any(|sample| sample[0].abs() > 1000));
    assert!(whole == play(1000));
}

#[test]
fn a_timer_sets_its_flag_in_time() {
    let mut chip = Ym2612::new();
    // Timer B: two times sixteen samples.
    for (register, value) in [(0x26, 0xFE), (0x27, 0x0A)] {
        chip.write(0, register, 0, false);
        chip.write(1, value, 0, false);
    }
    let end = 32 * SAMPLE;
    assert_eq!(chip.status(end - 1, false) & 3, 0);
    assert_eq!(chip.status_stable_until(end - 1), end);
    assert_eq!(chip.status(end, false) & 3, 2);
}

#[test]
fn a_sample_written_at_the_very_end_of_a_frame_is_heard_in_the_next() {
    let mut chip = Ym2612::new();
    let send = |chip: &mut Ym2612, port, register, value, now| {
        chip.write(port, register, now, true);
        chip.write(port + 1, value, now, true);
    };
    send(&mut chip, 2, 0xB6, 0xC0, 0);
    send(&mut chip, 0, 0x2B, 0x80, 0);
    let frame = 100 * SAMPLE + SAMPLE / 2;
    for number in 0..4 {
        // Behind the last whole sample.
        send(
            &mut chip,
            0,
            0x2A,
            if number % 2 == 0 { 0xFF } else { 0 },
            frame - 1,
        );
        chip.run(frame, true);
        chip.rebase(frame);
        chip.samples.clear();
        send(&mut chip, 0, 0x2A, 0x80, 50 * SAMPLE);
        chip.run(60 * SAMPLE, true);
        let first = chip.samples[5][0];
        assert_eq!(first > 0, number % 2 == 0);
        assert!(first.abs() > 1000 && chip.samples[55][0].abs() < 1000);
    }
}

#[test]
fn looking_at_the_timer_does_not_change_the_keys_it_presses() {
    let play = |looks: bool| {
        let mut chip = Ym2612::new();
        let mut set = |register: u8, value: u8| {
            chip.write(0, register, 500, true);
            chip.write(1, value, 500, true);
        };
        for operator in [0x2, 0x6, 0xA, 0xE] {
            for (register, value) in [(0x30, 1), (0x40, 0), (0x50, 0x1F), (0x80, 4)] {
                set(register + operator, value);
            }
        }
        for register in [0xA6, 0xAC, 0xAD, 0xAE] {
            set(register, 0x22);
            set(register - 4, 0x69);
        }
        // Mode 80h with 64 samples from one overflow to the next.
        for (register, value) in [(0xB2, 7), (0xB6, 0xC0), (0x24, 0xF0), (0x27, 0x85)] {
            set(register, value);
        }
        if looks {
            for now in (600..200 * SAMPLE).step_by(100) {
                chip.status(now, true);
            }
        }
        chip.run(200 * SAMPLE, true);
        chip.samples
    };
    let samples = play(false);
    // It goes over at sample 64.5; the 65th is the last silent one.
    assert!(samples[..65].iter().all(|sample| sample == &[0; 2]));
    assert!(samples[65..80].iter().any(|sample| sample != &[0; 2]));
    assert!(samples == play(true));
}

#[test]
fn a_loaded_state_sounds_the_same() {
    let play = |loads: bool| {
        let mut chip = Ym2612::new();
        let mut seed = 11;
        let (mut heard, mut state) = (Vec::new(), vec![0; 4096]);
        for frame in 0..300 {
            for at in 1..=40 {
                write_random(&mut chip, &mut seed, at * 3000, true);
                // Samples from the program, the last of them after the frame's last own one.
                chip.write(0, 0x2A, at * 3000 + 50, true);
                chip.write(1, (frame * 7 + at * 31) as u8, at * 3000 + 50, true);
                chip.write(0, 0x2B, at * 3000 + 50, true);
                chip.write(1, 0x80, at * 3000 + 50, true);
            }
            chip.run(120_100, true);
            chip.rebase(120_100);
            heard.append(&mut chip.samples);
            if loads {
                // A silent stretch between saving and loading never happened.
                chip.sync(&mut StateCodec::save(&mut state, 0, 1), 0);
                chip.run(50_000, false);
                if frame % 2 == 0 {
                    chip = Ym2612::new();
                }
                chip.sync(&mut StateCodec::load(&state, 0, 1), 0);
            }
        }
        heard
    };
    let plain = play(false);
    assert!(plain.iter().any(|sample| sample[0].abs() > 1000));
    assert!(plain == play(true));
}

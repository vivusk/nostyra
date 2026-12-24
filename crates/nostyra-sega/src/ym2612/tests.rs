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

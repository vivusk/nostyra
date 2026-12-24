use super::*;

/// Tones, drums and settings, spread over some frames.
fn play(chip: &mut Ym2413, mut out: Option<&mut StepBuffer>) {
    chip.write_select(1, 0, None);
    let writes = [
        (0x30, 0x10),
        (0x10, 0xAC),
        (0x20, 0x18),
        (0x31, 0x72),
        (0x11, 0x40),
        (0x21, 0x3B),
        (0x0E, 0x20),
        (0x16, 0x20),
        (0x26, 0x05),
        (0x0E, 0x3F),
        (0x20, 0x08),
        (0x0E, 0x2A),
        (0x33, 0xF0),
        (0x23, 0x17),
        (0x0E, 0x00),
    ];
    for (at, (register, value)) in writes.into_iter().enumerate() {
        chip.write_address(register);
        chip.write_data(value, 500 + at as i32 * 7001, out.as_deref_mut());
    }
    chip.run(150_000, out);
}

fn seen(chip: &Ym2413) -> (Vec<(u32, u32)>, u32, i32) {
    let slots = chip.slots.iter().map(|slot| (slot.level(), slot.phase));
    (slots.collect(), chip.counter, chip.clock)
}

#[test]
fn listening_changes_nothing_that_the_program_sees() {
    let mut steps = StepBuffer::new(48_000.0, 3_579_545.0, 200_000);
    let (mut heard, mut muted) = (Ym2413::new(), Ym2413::new());
    play(&mut heard, Some(&mut steps));
    play(&mut muted, None);
    assert_eq!(seen(&heard), seen(&muted));
    let mut loudest = 0;
    steps.finish(150_000, |_, level| loudest = loudest.max(level[0]));
    assert!(loudest > 1000, "{loudest}");
}

#[test]
fn small_pieces_give_the_same_as_large_ones() {
    let (mut one, mut many) = (Ym2413::new(), Ym2413::new());
    play(&mut one, None);
    play(&mut many, None);
    one.run(400_000, None);
    for end in (150_000..=400_000).step_by(1000) {
        many.run(end, None);
    }
    assert_eq!(seen(&one), seen(&many));
}

#[test]
fn a_loaded_state_sounds_the_same() {
    let sound = |loads: bool| {
        let mut steps = StepBuffer::new(48_000.0, 3_579_545.0, 200_000);
        let (mut chip, mut heard) = (Ym2413::new(), Vec::new());
        for _ in 0..4 {
            play(&mut chip, Some(&mut steps));
            // The first voice, with the strongest feedback, over the end of the frame.
            for (register, value) in [(3, 7), (0x30, 0), (0x20, 0x19), (0x0E, 0x28)] {
                chip.write_address(register);
                chip.write_data(value, 150_000, Some(&mut steps));
            }
            chip.run(180_000, Some(&mut steps));
            chip.rebase(180_000);
            steps.finish(180_000, |_, level| heard.push(level));
            if loads {
                let mut state = [0; 4096];
                chip.sync(&mut StateCodec::save(&mut state, 0, 1), 0);
                // A silent stretch between saving and loading never happened.
                chip.run(50_000, None);
                chip.sync(&mut StateCodec::load(&state, 0, 1), 0);
            }
        }
        heard
    };
    assert!(sound(false) == sound(true));
}

//! What a program hears.

use super::*;

/// A chip with a voice that repeats one block of the highest sample there is.
fn playing() -> Side {
    let mut side = Side::default();
    let place = 0x3000;
    for (i, value) in [
        0x0700, 0x7777, 0x7777, 0x7777, 0x7777, 0x7777, 0x7777, 0x7777,
    ]
    .into_iter()
    .enumerate()
    {
        side.sound.memory[place + i] = value;
    }
    let second = 0x400;
    for (at, value) in [
        (0x00, 0x3FFF),
        (0x02, 0x1FFF),
        (0x04, 0x1000),
        (0x06, 0x000F),
        (0x08, 0x1FC0),
        (0x1C0, 0),
        (0x1C2, place as u16),
        (register::HEARD, 1),
        (register::HEARD + 8, 1),
        (register::MIXER, 0xFFF),
        (register::ATTRIBUTES, 0xC000),
    ] {
        side.write_sound(second + at as u32, value);
    }
    side.write_sound(0x788, 0x3FFF);
    side.write_sound(0x78A, 0x3FFF);
    side.write_sound(second + register::KEY_ON as u32, 1);
    side
}

fn pass(side: &mut Side, samples: u64) {
    side.time += samples * SAMPLE;
    side.run_sound();
}

#[test]
fn a_voice_is_heard_on_both_sides_as_loud_as_told() {
    let mut side = playing();
    pass(&mut side, 2000);
    let [.., left, right] = side.sound.heard[..] else {
        panic!("nothing was heard");
    };
    assert!((0x6E00..0x7000).contains(&left), "{left:X}");
    assert!((left / 2 - right).abs() < 8, "{left} {right}");
    assert_eq!(side.read_sound(0x400 + register::ENDED as u32), 1);
}

#[test]
fn a_silenced_half_plays_on_unheard() {
    let mut side = playing();
    side.write_sound(0x400 + register::ATTRIBUTES as u32, 0x8000);
    pass(&mut side, 2000);
    assert!(side.sound.heard.iter().all(|sample| *sample == 0));
    assert_eq!(side.read_sound(0x400 + register::ENDED as u32), 1);
    side.write_sound(0x400 + register::ATTRIBUTES as u32, 0xC000);
    pass(&mut side, 100);
    assert!(side.sound.heard.last().is_some_and(|right| *right > 0x3000));
}

#[test]
fn a_place_that_is_watched_raises_an_interrupt() {
    let mut side = playing();
    side.write_sound(register::WATCHED as u32 + 2, 0x3003);
    side.write_sound(register::ATTRIBUTES as u32, 0xC040);
    assert_eq!(side.read_sound(register::INTERRUPTS as u32), 0);
    pass(&mut side, 100);
    assert_eq!(side.read_sound(register::INTERRUPTS as u32), 4);
    assert_ne!(side.io.stat >> LINE & 1, 0);
    side.write_sound(register::ATTRIBUTES as u32, 0xC000);
    assert_eq!(side.read_sound(register::INTERRUPTS as u32), 0);
}

#[test]
fn a_stream_is_heard_in_order_and_ends() {
    let mut side = Side::default();
    // Counts up on the left, down on the right.
    let (at, blocks) = (0x1_0000, 5);
    for i in 0..blocks * 256 {
        let block = at + i / 256 * 1024 + i % 256 * 2;
        let value = i as i16 * 8 + 8;
        side.memory[block..block + 2].copy_from_slice(&value.to_le_bytes());
        side.memory[block + 512..block + 514].copy_from_slice(&(-value).to_le_bytes());
    }
    for (place, value) in [
        (0x400 + register::MIXER, 0xFC0),
        (0x794, 0x7FFF),
        (0x796, 0x7FFF),
        (0x788, 0x3FFF),
        (0x78A, 0x3FFF),
        (0x400 + register::STREAM, 2),
    ] {
        side.write_sound(place as u32, value);
    }
    for (place, value) in [
        (0x1500, at as u32),
        (0x1504, 0x10),
        (0x1506, blocks as u32 * 16),
        (0x1508, 0x0100_0201),
    ] {
        let bytes = if place & 0xC == 4 { 2 } else { 4 };
        side.write_dma_part(place, bytes, value);
    }
    side.run_until(256 * 8 * SAMPLE);
    side.run_sound();
    assert_eq!(side.read_dma(0x1508) >> 24 & 1, 0);
    let heard: Vec<[i16; 2]> = side.sound.heard.as_chunks::<2>().0.to_vec();
    let first = heard.iter().position(|pair| pair[0] != 0).unwrap();
    for i in 0..blocks * 256 {
        let value = i as i32 * 8 + 8;
        let [left, right] = heard[first + i].map(i32::from);
        assert!(
            (left - value).abs() < 4 && (right + value).abs() < 4,
            "{i}: {left} {right}"
        );
    }
}

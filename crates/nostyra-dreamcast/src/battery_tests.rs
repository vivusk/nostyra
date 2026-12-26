//! What a console keeps: its memory cards, its calendar, and what the states hold of the packs in
//! its controllers.

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use crate::bus::CLOCK;
use crate::console::Console;
use crate::vmu::date;

const JOYPAD: u32 = 1;
const DISC: &str = "nostyra-test-dc.gdi";
const PROGRAM: &str = "nostyra-test-dc-load.elf";

/// With one of our programs. Only a disc is started again after the menu.
fn console(file: &str) -> Console {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-assets/roms");
    Console::open(&std::path::Path::new(folder).join(file))
        .unwrap_or_else(|error| panic!("{error}"))
}

fn run(console: &mut Console, pictures: u32, input: &Input) {
    let outputs = Outputs {
        video: false,
        audio: false,
    };
    (0..pictures).for_each(|_| console.step(input, outputs));
}

/// Another byte everywhere, and other ones on each card.
fn write_cards(console: &mut Console) -> Vec<Vec<u8>> {
    let cards = &mut console.bus.maple.cards;
    for (card, number) in cards.iter_mut().zip(1_usize..) {
        for (at, byte) in card.data.iter_mut().enumerate() {
            *byte = (at * number / 7) as u8 ^ number as u8;
        }
    }
    cards.iter().map(|card| card.data.to_vec()).collect()
}

fn cards(console: &Console) -> Vec<Vec<u8>> {
    let cards = &console.bus.maple.cards;
    cards.iter().map(|card| card.data.to_vec()).collect()
}

/// The program leaves to the menu, and the machine starts again.
fn leave(console: &mut Console) {
    console.cpu.pc = 0x8C00_10E0;
    console.cpu.sleeps = false;
    console.cpu.r[4] = 1;
    run(console, 1, &Input::NONE);
    assert!(console.clock < CLOCK / 50, "it did not start again");
}

#[test]
fn memory_cards_survive_a_reset() {
    let mut console = console(DISC);
    let written = write_cards(&mut console);
    console.reset();
    assert!(cards(&console) == written);
    leave(&mut console);
    assert!(cards(&console) == written);
}

/// It goes on, and is not set again: the host is asked for its date only by a frontend.
#[test]
fn the_calendar_survives_the_menu() {
    let mut console = console(DISC);
    console.bus.aica.set_date(1_798_288_496, console.clock);
    run(&mut console, 150, &Input::NONE);
    let now = |console: &Console| console.bus.aica.seconds(console.clock);
    let before = now(&console);
    assert_eq!(date(before)[..2], [(2026 % 256) as u8, (2026 / 256) as u8]);
    leave(&mut console);
    assert!(now(&console).abs_diff(before) <= 1);
    run(&mut console, 150, &Input::NONE);
    assert!((2..=3).contains(&(now(&console) - before)));
}

#[test]
fn every_card_has_a_file_of_its_own() {
    let mut console = console(PROGRAM);
    let written = write_cards(&mut console);
    let first = console.save_file_name();
    let mut files = vec![first.unwrap_or_default()];
    let (_, data) = console.save_file().expect("the first card");
    assert!(*data == written[0][..]);
    for ((name, data), written) in console.more_save_files().into_iter().zip(&written[1..]) {
        assert!(*data == written[..], "{name}");
        files.push(name);
    }
    let game = "nostyra-test-dc-load";
    assert_eq!(
        files,
        ["A1", "B1", "C1", "D1"].map(|port| format!("{game}.{port}.bin"))
    );
}

/// Seven strengths up to the strongest that frontends know, for controllers that are there.
#[test]
fn a_motor_shakes_as_strongly_as_wanted() {
    let mut console = console(PROGRAM);
    let mut input = Input::NONE;
    input.devices[..4].copy_from_slice(&[JOYPAD, JOYPAD, JOYPAD, 0]);
    run(&mut console, 1, &input);
    let clock = console.clock;
    for (motor, power) in console
        .bus
        .maple
        .motors
        .iter_mut()
        .zip([0x10, 0x04, 0x70, 0x70])
    {
        assert!(motor.set([0x11, power, 7, 0], clock));
    }
    let expected = [9362, 37448, 0xFFFF, 0];
    let shakes = |console: &Console| {
        let rumble = console.rumble();
        assert!(rumble.iter().all(|motors| motors[1] == 0));
        [0, 1, 2, 3].map(|port| u32::from(rumble[port][0]))
    };
    for (shake, expected) in shakes(&console).into_iter().zip(expected) {
        assert!(shake.abs_diff(expected) <= 1, "{shake} {expected}");
    }
    // A state holds them, for as long as they have left.
    let before = shakes(&console);
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    console.reset();
    run(&mut console, 1, &input);
    assert_eq!(shakes(&console), [0; 4]);
    assert!(console.load_state(&state));
    assert_eq!(shakes(&console), before);
    run(&mut console, 290, &input);
    assert_eq!(shakes(&console), before);
    run(&mut console, 20, &input);
    assert_eq!(shakes(&console), [0; 4]);
}

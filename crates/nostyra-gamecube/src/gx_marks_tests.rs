//! Marks that call the game while it has not answered the one before.

use super::*;

const RING: u32 = 0x10_0000;

/// A console whose ring holds these commands for the pixel engine, each in its own line.
fn with_commands(model: Model, commands: &[u32]) -> Console {
    let mut console = Console::of(model);
    for (i, &command) in commands.iter().enumerate() {
        let line = &mut console.ram[RING as usize + 32 * i..][..5];
        line[0] = 0x61;
        line[1..].copy_from_slice(&command.to_be_bytes());
    }
    let bytes = 32 * commands.len() as u32;
    set_pair(&mut console.hw, ring::BASE, RING);
    set_pair(&mut console.hw, ring::END, RING + 0xFFE0);
    set_pair(&mut console.hw, ring::READ, RING);
    console.gx.distance = bytes;
    console.hw.set32(0x3004, cause::TOKEN);
    console.hw.set(0x100A, 1);
    console.hw.set(ring::CONTROL, 1);
    console
}

/// The library sends each mark twice, first the one that calls.
const COMMANDS: [u32; 6] = [
    0x4800_0001,
    0x4700_0001,
    0x4800_0002,
    0x4700_0002,
    0x4700_0003,
    0x4500_0002,
];

/// What is heard: the last mark, and whether it calls and the picture is finished.
fn heard(console: &mut Console) -> (u16, u16) {
    console.run_commands();
    (console.hw.get(0x100E), console.hw.get(0x100A) >> 2)
}

#[test]
fn the_wii_hears_every_call() {
    let mut console = with_commands(Model::Wii, &COMMANDS);
    assert_eq!(heard(&mut console), (1, 1));
    // Nothing goes on without an answer.
    assert_eq!(heard(&mut console), (1, 1));
    assert_eq!(console.gx.cp_read(ring::STATUS, &console.hw) & 0x0C, 0);
    console.register_write(0x100A, 1 | 4);
    assert_eq!(heard(&mut console), (3, 3));
    assert_eq!(console.gx.cp_read(ring::STATUS, &console.hw) & 0x0C, 0x0C);
}

/// The library answers a call by writing back what it read, with the flag of that call.
#[test]
fn an_answer_leaves_the_other_call() {
    for model in [Model::GameCube, Model::Wii] {
        let mut console = with_commands(model, &[0x4800_0001, 0x4500_0002]);
        assert_eq!(heard(&mut console), (1, 3));
        let read = console.register_read(0x100A);
        console.register_write(0x100A, read | 4);
        assert_eq!(heard(&mut console), (1, 2));
    }
}

#[test]
fn a_wii_game_that_does_not_listen_is_not_waited_for() {
    let mut console = with_commands(Model::Wii, &COMMANDS);
    console.hw.set(0x100A, 0);
    assert_eq!(heard(&mut console), (3, 3));
}

#[test]
fn the_gamecube_stays_as_it_was() {
    let mut console = with_commands(Model::GameCube, &COMMANDS);
    assert_eq!(heard(&mut console), (3, 2));
}

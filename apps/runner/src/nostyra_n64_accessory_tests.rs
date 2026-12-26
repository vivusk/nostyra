//! The way of a motor command from a Nintendo 64 program through our core to the host, and the
//! option for what is plugged into the first controller.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::path::Path;
use std::sync::PoisonError;

use libretro_host::{NullAudioSink, NullVideoSink};
use system_catalog::NOSTYRA_N64;

use crate::real_core_session_loader::{core_built, how_to_get, load_session_with};
use crate::runner_held_input::HeldInput;
use crate::runner_real_core_suite::{repo, scratch, CORE_LOCK};

/// Turns the motor on and off for ever: copies one of the four messages from 0x800 on from the
/// cartridge into memory, hands it to the serial interface and fetches the answer, which is when
/// the controller gets the message.
const PROGRAM: [u32; 39] = [
    0x3C08_B000, // lui   t0, 0xB000
    0x3508_0800, // ori   t0, t0, 0x800
    0x240F_0000, // li    t7, 0
    0x3C09_A000, // again: lui t1, 0xA000
    0x3529_0400, // ori   t1, t1, 0x400
    0x240A_0010, // li    t2, 16
    0x8D0B_0000, // copy: lw t3, 0(t0)
    0xAD2B_0000, // sw    t3, 0(t1)
    0x2508_0004, // addiu t0, t0, 4
    0x2529_0004, // addiu t1, t1, 4
    0x254A_FFFF, // addiu t2, t2, -1
    0x1540_FFFA, // bnez  t2, copy
    0,
    0x3C0C_A480, // lui   t4, 0xA480
    0x240D_0400, // li    t5, 0x400
    0xAD8D_0000, // sw    t5, 0(t4)
    0x3C0D_1FC0, // lui   t5, 0x1FC0
    0x35AD_07C0, // ori   t5, t5, 0x7C0
    0xAD8D_0010, // sw    t5, 0x10(t4)
    0x3C0E_0004, // lui   t6, 4
    0x25CE_FFFF, // sent: addiu t6, t6, -1
    0x15C0_FFFE, // bnez  t6, sent
    0,
    0x240D_0480, // li    t5, 0x480
    0xAD8D_0000, // sw    t5, 0(t4)
    0x3C0D_1FC0, // lui   t5, 0x1FC0
    0x35AD_07C0, // ori   t5, t5, 0x7C0
    0xAD8D_0004, // sw    t5, 4(t4)
    0x3C0E_0004, // lui   t6, 4
    0x25CE_FFFF, // answered: addiu t6, t6, -1
    0x15C0_FFFE, // bnez  t6, answered
    0,
    0x25EF_0040, // addiu t7, t7, 0x40
    0x31EF_00C0, // andi  t7, t7, 0xC0
    0x3C08_B000, // lui   t0, 0xB000
    0x3508_0800, // ori   t0, t0, 0x800
    0x010F_4021, // addu  t0, t0, t7
    0x1000_FFDD, // b     again
    0,
];

/// The motor answers once it is unlocked. The checksum of an address is in its last bits.
/// "Write 32 times `value` to `address` of the accessory".
fn message(address: [u8; 2], value: u8) -> [u8; 64] {
    let mut message = [0; 64];
    message[..3].copy_from_slice(&[0x23, 0x01, 0x03]);
    message[3..5].copy_from_slice(&address);
    message[5..37].fill(value);
    message[37..39].copy_from_slice(&[0xFF, 0xFE]);
    message[63] = 1;
    message
}

fn write_program(path: &Path) {
    let mut rom = std::fs::read(repo("test-assets/roms/nostyra-test.z64")).unwrap();
    rom[0x40..0x1000].fill(0);
    for (place, word) in rom[0x40..].chunks_exact_mut(4).zip(PROGRAM) {
        place.copy_from_slice(&word.to_be_bytes());
    }
    let unlock = message([0x80, 0x01], 0x80);
    let motor = |on| message([0xC0, 0x1B], on);
    let messages = [unlock, motor(1), unlock, motor(0)].concat();
    rom[0x800..0x900].copy_from_slice(&messages);
    std::fs::write(path, rom).unwrap();
}

#[test]
fn the_motor_turns_only_with_a_rumble_pak() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(NOSTYRA_N64.id) {
        eprintln!("skipped: {}", how_to_get(NOSTYRA_N64.id));
        return;
    }
    let dir = scratch("n64-accessory");
    let rom = dir.path().join("motor.z64");
    write_program(&rom);
    let pak = &NOSTYRA_N64.player_options[0];
    let turning = pak.values.iter().map(|(value, _)| {
        let options = [(pak.key.to_owned(), (*value).to_owned())];
        let mut session = load_session_with(NOSTYRA_N64.id, &rom, dir.path(), &options);
        let (mut video, mut audio) = (NullVideoSink::default(), NullAudioSink::default());
        let turning = (0..120).filter(|_| {
            let mut input = HeldInput::None;
            session
                .run_frame(&mut video, &mut audio, &mut input)
                .unwrap();
            assert_eq!(session.rumble(1), [0; 2], "nobody else's");
            session.rumble(0) != [0; 2]
        });
        (*value, turning.count())
    });
    let turning: Vec<_> = turning.collect();
    let frames = |value| turning.iter().find(|(v, _)| *v == value).unwrap().1;
    assert_eq!(frames("controller pak"), 0, "a memory card has no motor");
    for value in ["automatic", "rumble pak"] {
        let on = frames(value);
        assert!(on > 10 && on < 110, "{value}: on and off again: {on}");
    }
}

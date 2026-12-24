//! The backup memories, used as Nintendo's libraries use them.

use nostyra_core_kit::SavedState;

use crate::backup::{Backup, Kind};
use crate::test_programs::{console, state, STOP};

const LATER: u64 = 1 << 30;

fn command(backup: &mut Backup, value: u8) {
    backup.write(0x0E00_5555, 0xAA);
    backup.write(0x0E00_2AAA, 0x55);
    backup.write(0x0E00_5555, value);
}

fn erase_sector(backup: &mut Backup, address: u32) {
    command(backup, 0x80);
    backup.write(0x0E00_5555, 0xAA);
    backup.write(0x0E00_2AAA, 0x55);
    backup.write(address, 0x30);
}

fn write_flash(backup: &mut Backup, address: u32, value: u8) {
    command(backup, 0xA0);
    backup.write(address, value);
}

#[test]
fn sram_is_32_kib_and_repeats() {
    let mut backup = Backup::new(Kind::Sram);
    backup.write(0x0E00_0001, 0x12);
    assert_eq!(backup.read(0x0E00_8001), 0x12);
    assert_eq!(backup.memory().len(), 0x8000);
    assert_eq!(backup.memory()[..3], [0xFF, 0x12, 0xFF]);
}

#[test]
fn flash_needs_its_commands() {
    for (kind, id, size) in [
        (Kind::Flash64, [0x32, 0x1B], 0x1_0000),
        (Kind::Flash128, [0x62, 0x13], 0x2_0000),
    ] {
        let mut backup = Backup::new(kind);
        assert_eq!(backup.memory().len(), size);
        backup.write(0x0E00_1000, 0x12);
        assert_eq!(backup.read(0x0E00_1000), 0xFF);
        command(&mut backup, 0x90);
        assert_eq!([0, 1].map(|at| backup.read(0x0E00_0000 + at)), id);
        command(&mut backup, 0xF0);
        assert_eq!(backup.read(0x0E00_0000), 0xFF);
        write_flash(&mut backup, 0x0E00_1000, 0x12);
        write_flash(&mut backup, 0x0E00_2000, 0x34);
        // Without erasing, bits can only be cleared.
        write_flash(&mut backup, 0x0E00_2000, 0x5C);
        assert_eq!(backup.read(0x0E00_2000), 0x14);
        erase_sector(&mut backup, 0x0E00_1000);
        assert_eq!(backup.read(0x0E00_1000), 0xFF);
        assert_eq!(backup.read(0x0E00_2000), 0x14);
        assert_eq!(backup.memory()[0x2000], 0x14);
    }
}

#[test]
fn large_flash_has_two_banks() {
    let mut backup = Backup::new(Kind::Flash128);
    for bank in [1, 0] {
        command(&mut backup, 0xB0);
        backup.write(0x0E00_0000, bank);
        write_flash(&mut backup, 0x0E00_0005, 0x40 + bank);
    }
    assert_eq!(backup.read(0x0E00_0005), 0x40);
    assert_eq!(backup.memory()[5], 0x40);
    assert_eq!(backup.memory()[0x1_0005], 0x41);
}

fn send(backup: &mut Backup, value: u64, bits: u32) {
    for bit in (0..bits).rev() {
        backup.write_bit(value >> bit & 1 != 0, 0);
    }
}

#[test]
fn eeprom_blocks_lie_forwards_in_the_file() {
    const DATA: u64 = 0x0123_4567_89AB_CDEF;
    for (bits, size) in [(6, 512), (14, 8192)] {
        let mut backup = Backup::new(Kind::Eeprom);
        // Not known yet: room for the larger one.
        assert_eq!(backup.memory().len(), 8192);
        backup.expect_bits(2 + bits + 64 + 1);
        assert_eq!(backup.memory().len(), size);
        send(&mut backup, 0b10, 2);
        send(&mut backup, 3, bits);
        send(&mut backup, DATA, 64);
        send(&mut backup, 0, 1);
        assert_eq!(backup.read_bit(0), 0, "still busy");
        assert_eq!(backup.read_bit(LATER), 1);
        assert_eq!(backup.memory()[24..32], DATA.to_be_bytes());
        send(&mut backup, 0b11, 2);
        send(&mut backup, 3, bits);
        send(&mut backup, 0, 1);
        let mut read = || u64::from(backup.read_bit(LATER));
        assert_eq!([read(), read(), read(), read()], [0; 4]);
        assert_eq!((0..64).fold(0, |data, _| data << 1 | read()), DATA);
    }
}

/// Frontends keep the size of a state and count on it never to grow.
#[test]
fn an_early_state_does_not_hide_the_size_of_an_eeprom() {
    let mut console = console(b"EEPROM_V124", &[STOP]);
    let early = state(&mut console);
    console.backup.expect_bits(9);
    assert_eq!(console.battery_ram().len(), 512);
    let size = console.state_size();
    assert!(size < early.len());
    assert!(console.load_state(&early));
    assert_eq!(console.battery_ram().len(), 512);
    assert_eq!(console.state_size(), size);
}

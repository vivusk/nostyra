//! Saves as games reach them: through the PIF, and over the bus of the cartridge.
//!
//! The places in the block and the order of the bytes were read off `.srm` files that
//! Mupen64Plus-Next wrote.

use nostyra_core_kit::{Machine, SavedState};

use crate::console::Console;
use crate::memory::Ram;
use crate::paks::{Paks, Plugged};
use crate::saves::{Saves, DOMAIN, SIZE};
use crate::si::{Controller, Si};
use crate::state_tests::{state, SMALL};

const SRAM: usize = 0x2_0800;
const FLASH: usize = 0x2_8800;
const COMMAND: u32 = DOMAIN.start + 0x1_0000;

/// Sends one command to a channel and returns the answer.
fn ask(saves: &mut Saves, large: bool, channel: usize, command: &[u8], answer: usize) -> Vec<u8> {
    let mut si = Si::new();
    si.controllers[0] = Some(Controller::default());
    si.controllers[1] = Some(Controller::default());
    let at = channel + 2;
    si.pif[channel] = command.len() as u8;
    si.pif[channel + 1] = answer as u8;
    si.pif[at..at + command.len()].copy_from_slice(command);
    let end = at + command.len() + answer;
    si.pif[end] = 0xFE;
    si.talk(saves, large);
    if si.pif[channel + 1] & 0x80 != 0 {
        return Vec::new();
    }
    si.pif[at + command.len()..end].to_vec()
}

#[test]
fn the_block_has_the_size_of_other_cores() {
    assert_eq!(SIZE, 296_960);
}

#[test]
fn eeprom_keeps_blocks_of_eight_bytes() {
    let mut saves = Saves::new();
    let data = [1, 2, 3, 4, 5, 6, 7, 8];
    let mut write = vec![5, 3];
    write.extend(data);
    assert_eq!(ask(&mut saves, false, 4, &write, 1), [0]);
    assert_eq!(ask(&mut saves, false, 4, &[4, 3], 8), data);
    assert_eq!(saves.bytes[24..32], data);
    // The small chip has 64 blocks, the large one 256.
    assert_eq!(ask(&mut saves, false, 4, &[4, 64 + 3], 8), data);
    assert_eq!(ask(&mut saves, true, 4, &[4, 64 + 3], 8), [0xFF; 8]);
    assert_eq!(ask(&mut saves, false, 4, &[0], 3), [0, 0x80, 0]);
    assert_eq!(ask(&mut saves, true, 4, &[0], 3), [0, 0xC0, 0]);
}

#[test]
fn a_controller_pak_is_in_the_first_controller_only() {
    let mut saves = Saves::new();
    assert_eq!(ask(&mut saves, false, 0, &[0], 3), [5, 0, 1]);
    assert_eq!(ask(&mut saves, false, 1, &[0], 3), [5, 0, 1]);
    assert!(ask(&mut saves, false, 2, &[0], 3).is_empty());

    let mut write = vec![3, 0x04, 0x20];
    write.extend(0..32);
    let sum = ask(&mut saves, false, 0, &write, 1);
    let read = ask(&mut saves, false, 0, &[2, 0x04, 0x20], 33);
    assert_eq!(read[..32], write[3..]);
    assert_eq!(read[32], sum[0]);
    assert_eq!(saves.bytes[0x800 + 0x420..][..32], write[3..]);

    let before = saves.bytes.clone();
    ask(&mut saves, false, 1, &write, 1);
    assert!(saves.bytes == before);
}

#[test]
fn a_motor_turns_once_it_is_unlocked() {
    let mut saves = Saves::new();
    let mut paks = Paks::default();
    let mut write = |paks: &mut Paks, port, at, value| {
        paks.write(port, at, &[value; 32], &mut saves);
        paks.read(port, at, &mut saves)[31]
    };
    for port in 0..4 {
        assert_eq!(write(&mut paks, port, 0xC000, 1), 0);
        assert_eq!(write(&mut paks, port, 0x8000, 0xFE), 0);
        assert_eq!(write(&mut paks, port, 0x8000, 0x80), 0x80);
        assert_eq!(write(&mut paks, port, 0xC000, 1), 1);
        assert!(paks.is_turning(port));
        assert_eq!(write(&mut paks, port, 0xC000, 0), 0);
        assert!(!paks.is_turning(port));
    }
    // The first bank of the memory next to the motor.
    assert_eq!(write(&mut paks, 0, 0x8000, 0), 0x80);
    assert_eq!(write(&mut paks, 1, 0x8000, 0), 0);

    paks.first = Plugged::Memory;
    assert_eq!(write(&mut paks, 0, 0x8000, 0x80), 0);
    assert_eq!(write(&mut paks, 0, 0x0020, 7), 7);
    paks.first = Plugged::Motor;
    assert_eq!(write(&mut paks, 0, 0x8000, 0x80), 0x80);
    assert_eq!(write(&mut paks, 0, 0x0020, 7), 0);
}

/// Conker's Bad Fur Day looks for a motor also where there is a memory. Mario Kart 64 saves on
/// the memory.
#[test]
fn games_keep_the_memory_unless_it_hides_the_motor() {
    assert_eq!(Plugged::for_game(*b"GE"), Plugged::Motor);
    for code in [b"FU", b"KT"] {
        assert_eq!(Plugged::for_game(*code), Plugged::Both);
    }
}

#[test]
fn sram_lies_in_swapped_words() {
    let (mut saves, mut ram) = (Saves::new(), Ram::new());
    for n in 0..16 {
        ram.write8(0x100 + n, n as u8);
    }
    saves.copy_from_ram(DOMAIN.start + 0x20, &ram, 0x100, 16);
    assert_eq!(saves.bytes[SRAM + 0x20..][..8], [3, 2, 1, 0, 7, 6, 5, 4]);
    assert_eq!(saves.read32(DOMAIN.start + 0x24), 0x0405_0607);
    saves.copy_to_ram(DOMAIN.start + 0x22, &mut ram, 0x200, 4);
    assert_eq!(ram.read32(0x200), 0x0203_0405);
}

#[test]
fn flash_is_erased_and_written_by_commands() {
    let (mut saves, mut ram) = (Saves::new(), Ram::new());
    saves.write32(COMMAND, 0xE100_0000);
    saves.copy_to_ram(DOMAIN.start, &mut ram, 0, 8);
    assert_eq!(ram.read32(0), 0x1111_8001);

    let mut write_page = |saves: &mut Saves, page: u32, value: u8| {
        for n in 0..128 {
            ram.write8(n, value);
        }
        saves.write32(COMMAND, 0xB400_0000);
        saves.copy_from_ram(DOMAIN.start, &ram, 0, 128);
        saves.write32(COMMAND, 0xA500_0000 | page);
        assert_eq!(saves.read32(DOMAIN.start), 0x008C_008C);
        saves.write32(COMMAND, 0xF000_0000);
    };
    write_page(&mut saves, 130, 0x3C);
    // Without erasing, bits only go to 0.
    write_page(&mut saves, 130, 0x0F);
    // Page 130 is at 0x4100, and the chip counts in steps of two bytes.
    assert_eq!(saves.read32(DOMAIN.start + 0x2080), 0x0C0C_0C0C);
    assert_eq!(saves.bytes[FLASH + 0x4100], 0x0C);
    assert_eq!(saves.bytes[FLASH + 0x4180], 0xFF);

    write_page(&mut saves, 2, 0x55);
    saves.write32(COMMAND, 0x4B00_0000 | 128);
    saves.write32(COMMAND, 0x7800_0000);
    assert_eq!(saves.bytes[FLASH + 0x4100], 0xFF);
    assert_eq!(saves.bytes[FLASH + 0x100], 0x55);
}

#[test]
fn the_frontend_hears_of_the_motor() {
    const { assert!(Console::HAS_RUMBLE) };
    let mut rom = vec![0; 0x1000];
    rom[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
    // The code of GoldenEye, which looks for a memory first.
    rom[0x3B..0x3F].copy_from_slice(b"NGEE");
    let mut console = Console::new(&rom).unwrap();
    assert_eq!(console.si.paks.first, Plugged::Motor);
    for (at, value) in [(0x8000, 0x80), (0xC000, 1)] {
        let paks = &mut console.si.paks;
        paks.write(0, at, &[value; 32], &mut console.saves);
    }
    assert_eq!(console.rumble()[..2], [[0xFFFF, 0], [0, 0]]);
    console.restart();
    assert_eq!(console.rumble()[0], [0, 0]);
    assert_eq!(console.si.paks.first, Plugged::Motor);
}

/// A state from a player with the other choice, made while the motor turned.
#[test]
fn a_motor_that_is_not_there_does_not_turn() {
    let mut console = Console::new(SMALL).unwrap();
    for (at, value) in [(0x8000, 0x80), (0xC000, 1)] {
        let paks = &mut console.si.paks;
        paks.write(0, at, &[value; 32], &mut console.saves);
    }
    let turning = state(&mut console);
    let mut other = Console::new(SMALL).unwrap();
    other.si.paks.first = Plugged::Memory;
    assert!(other.load_state(&turning));
    assert_eq!(other.rumble()[0], [0, 0]);
    other.si.paks.first = Plugged::Motor;
    assert_eq!(other.rumble()[0], [0xFFFF, 0]);
}

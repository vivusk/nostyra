//! Cartridges and controllers, as programs see them.

use super::memory::Memory16;
use super::pads::{Players, Plugged, Port};
use super::*;
use crate::pads::*;

fn rom(size: usize) -> Vec<u8> {
    // Every 64 KiB start with their number.
    let mut rom = vec![0; size];
    for (number, block) in rom.chunks_mut(0x1_0000).enumerate() {
        block[1] = number as u8;
    }
    rom
}

fn with_header(size: usize, start: u32) -> Vec<u8> {
    let mut rom = rom(size);
    rom[0x1B0..0x1B4].copy_from_slice(b"RA\xF8\x20");
    rom[0x1B4..0x1B8].copy_from_slice(&start.to_be_bytes());
    rom
}

#[test]
fn the_contents_tell_an_interleaved_file() {
    let mut plain: Vec<u8> = (0..0x8000).map(|at| (at * 7 / 3) as u8).collect();
    plain[0x100..0x104].copy_from_slice(b"SEGA");
    let mut file = vec![0xAA; 0x200];
    for block in plain.chunks(0x4000) {
        file.extend(block.iter().skip(1).step_by(2));
        file.extend(block.iter().step_by(2));
    }
    assert!(is_interleaved(&file));
    assert!(deinterleave(&file) == plain);
    assert!(!is_interleaved(&plain));
    // Something behind the ROM makes it as long as one with a header.
    plain.extend([0xFF; 0x200]);
    assert!(!is_interleaved(&plain));
}

#[test]
fn battery_memory_hides_rom_only_when_told_to() {
    let mut memory = Memory16::new(&with_header(0x30_0000, 0x20_0001));
    let read = |memory: &Memory16, address| {
        (memory.read8(address)).unwrap_or_else(|| memory.read_cartridge8(address))
    };
    assert_eq!(read(&memory, 0x20_0001), 0x20);
    memory.write_control(0xA1_30F1, 1);
    memory.write_cartridge8(0x20_0001, 0x55);
    assert_eq!(read(&memory, 0x20_0001), 0x55);
    // Read only.
    memory.write_control(0xA1_30F1, 3);
    memory.write_cartridge8(0x20_0001, 0x66);
    assert_eq!(read(&memory, 0x20_0001), 0x55);
    memory.write_control(0xA1_30F1, 0);
    assert_eq!(read(&memory, 0x20_0001), 0x20);
    // The file ends with the last byte in use.
    assert_eq!(memory.battery_ram(true), [0xFF, 0x55]);
    assert_eq!(memory.battery_ram(false).len(), MAX_BATTERY);
}

#[test]
fn only_large_cartridges_switch_banks() {
    for (size, expected) in [(0x40_0000, 8), (0x50_0000, 0x48)] {
        let mut memory = Memory16::new(&rom(size));
        memory.write_control(0xA1_30F3, 9);
        assert_eq!(memory.read8(0x08_0001), Some(expected));
        memory.reset();
        assert_eq!(memory.read8(0x08_0001), Some(8));
    }
}

#[test]
fn sizes_in_between_repeat_their_last_part() {
    let memory = Memory16::new(&rom(0x14_0000));
    let block = |number: u32| memory.read8(number << 16 | 1);
    assert_eq!(
        [block(0x13), block(0x14), block(0x1F)],
        [Some(0x13), Some(0x10), Some(0x13)]
    );
}

fn players(pads: &[(usize, u16)]) -> Players {
    let mut all = [0; MAX_PORTS];
    for &(player, buttons) in pads {
        all[player] = buttons;
    }
    Players::new(&all)
}

/// What a port shows for each level a program puts on TH.
fn reads(port: &mut Port, players: &Players, levels: &[u8], now: i32) -> Vec<u8> {
    port.write_data(0x40, now);
    port.write_direction(0x40, now);
    let mut reads = Vec::new();
    for &level in levels {
        port.write_data(level, now);
        reads.push(port.read(players, 0, now) & 0x3F);
    }
    reads
}

#[test]
fn a_controller_with_six_buttons_shows_them_after_three_steps() {
    // A, Start and Up; then X, which is on the upper row.
    let players = players(&[(0, PAD_Y | PAD_START | PAD_UP | PAD_L)]);
    let levels = [0x40, 0, 0x40, 0, 0x40, 0, 0x40, 0];
    let (first, second) = (0x3E, 0x02);
    let mut port = Port::default();
    port.plugged = Plugged::Pad(0, false);
    let old = [first, second].repeat(4);
    assert_eq!(reads(&mut port, &players, &levels, 0), old);

    port = Port::default();
    port.plugged = Plugged::Pad(0, true);
    let found = reads(&mut port, &players, &levels, 1_000_000);
    assert_eq!(found[..5], old[..5]);
    // The third time low nothing is pressed below: that is the sign for six buttons.
    assert_eq!(found[5] & 0xF, 0);
    assert_eq!(found[6] & 0x30, 0x30);
    assert_eq!(found[6] & 0x0F, 0x0B);
}

#[test]
fn a_team_player_sends_four_controllers_in_turn() {
    let players = players(&[(0, PAD_UP), (1, PAD_DOWN), (2, PAD_B), (3, PAD_START)]);
    let mut port = Port::default();
    port.plugged = Plugged::TeamPlayer(0, false);
    port.write_direction(0x60, 0);
    port.write_data(0x60, 0);
    assert_eq!(port.read(&players, 0, 0) & 0xF, 3);
    let mut values = Vec::new();
    for step in 0..15 {
        port.write_data(if step % 2 == 0 { 0x20 } else { 0 }, 0);
        values.push(port.read(&players, 0, 0) & 0xF);
    }
    assert_eq!(values[7..15], [0xE, 0xF, 0xD, 0xF, 0xF, 0xE, 0xF, 0x7]);
}

/// Runs a program for one frame; what it left in the first words of RAM.
fn after_program(program: &[u16]) -> [u16; 4] {
    let mut rom = vec![0; 0x2_0000];
    rom[1] = 0xFF;
    rom[6] = 2;
    for (at, word) in program.iter().chain(&[0x60FE]).enumerate() {
        rom[0x200 + at * 2..][..2].copy_from_slice(&word.to_be_bytes());
    }
    let mut console = MegaDrive::new(&rom).unwrap();
    console.run_frame(&[0; MAX_PORTS], [Plugged::default(); 2], false, false);
    std::array::from_fn(|at| {
        let ram = &console.work_ram()[at * 2..];
        u16::from_ne_bytes([ram[0], ram[1]])
    })
}

#[test]
fn reading_the_sound_side_without_its_bus_gives_the_next_word() {
    // The sound processor runs and has the bus: `MOVE.W $A04000,D0`, `MOVE.W D0,$FF0000`.
    let without = [
        0x33FC, 0x0100, 0x00A1, 0x1200, 0x3039, 0x00A0, 0x4000, 0x33C0, 0x00FF, 0x0000,
    ];
    assert_eq!(after_program(&without)[0], 0x33C0);
    let mut with = vec![0x33FC, 0x0100, 0x00A1, 0x1100];
    with.extend(without);
    assert_eq!(after_program(&with)[0], 0);
}

#[test]
fn a_header_can_name_a_serial_chip() {
    let mut rom = rom(0x10_0000);
    rom[0x1B0..0x1B4].copy_from_slice(b"RA\xE8\x40");
    let memory = Memory16::new(&rom);
    // The chip's data line rests high; there is no ROM to be seen.
    assert_eq!(memory.read8(0x20_0001), None);
    assert_eq!(memory.read_cartridge8(0x20_0001) & 1, 1);
}

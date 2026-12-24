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
fn an_interleaved_file_gives_the_same_rom() {
    let plain: Vec<u8> = (0..0x8000).map(|at| (at * 7 / 3) as u8).collect();
    let mut file = vec![0xAA; 0x200];
    for block in plain.chunks(0x4000) {
        file.extend(block.iter().skip(1).step_by(2));
        file.extend(block.iter().step_by(2));
    }
    assert!(deinterleave(&file) == plain);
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

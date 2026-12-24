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

/// The Z80 looks at the second byte of a bank until it changes and counts how often; the
/// 68000 changes it with one byte, written after so many delays of 210,000 clocks.
fn looks_until_a_change(bank: u32, address: u32, value: u16, delays: u16) -> u16 {
    // LD HL,6000 and nine times LD (HL),bit: the bank.
    let mut z80 = vec![0x21, 0x00, 0x60];
    z80.extend((15..24).flat_map(|bit| [0x36, (bank >> bit & 1) as u8]));
    // LD HL,0 / LD A,(8001) / LD B,A
    z80.extend([0x21, 0, 0, 0x3A, 1, 0x80, 0x47]);
    // INC HL / LD (1F00),HL / LD A,(8001) / CP B / JR Z / JR $
    z80.extend([0x23, 0x22, 0, 0x1F]);
    z80.extend([0x3A, 1, 0x80, 0xB8, 0x28, 0xF6, 0x18, 0xFE]);
    let (high, low) = ((address >> 16) as u16, address as u16);
    #[rustfmt::skip]
    let program = [
        // Take the bus, end the reset, show battery memory instead of ROM.
        0x33FC, 0x0100, 0x00A1, 0x1100, 0x33FC, 0x0100, 0x00A1, 0x1200,
        0x13FC, 0x0001, 0x00A1, 0x30F1,
        // Copy the program and start it.
        0x41F9, 0x0000, 0x1000, 0x43F9, 0x00A0, 0x0000, 0x7030, 0x12D8, 0x51C8, 0xFFFC,
        0x33FC, 0x0000, 0x00A1, 0x1200, 0x323C, 100, 0x51C9, 0xFFFE,
        0x33FC, 0x0000, 0x00A1, 0x1100, 0x33FC, 0x0100, 0x00A1, 0x1200,
        // Wait, write, wait.
        0x343C, delays - 1, 0x323C, 3000, 0x51C9, 0xFFFE, 0x51CA, 0xFFF6,
        0x13FC, value, high, low, 0x323C, 3000, 0x51C9, 0xFFFE,
        // Take the bus again and keep the count.
        0x33FC, 0x0100, 0x00A1, 0x1100, 0x1039, 0x00A0, 0x1F01, 0xE148,
        0x1039, 0x00A0, 0x1F00, 0x33C0, 0x00FF, 0x0000, 0x60FE,
    ];
    let mut rom = rom(0x50_0000);
    rom[..0x1000].fill(0);
    rom[0x1B0..0x1BC].copy_from_slice(b"RA\xF8\x20\x00\x20\x00\x01\x00\x20\xFF\xFF");
    rom[1] = 0xFF;
    rom[6] = 2;
    rom[0x8_0001] = 8;
    for (at, word) in program.iter().enumerate() {
        rom[0x200 + at * 2..][..2].copy_from_slice(&word.to_be_bytes());
    }
    rom[0x1000..][..z80.len()].copy_from_slice(&z80);
    let mut console = MegaDrive::new(&rom).unwrap();
    for _ in 0..5 {
        console.run_frame(&[0; MAX_PORTS], [Plugged::default(); 2], false, false);
    }
    u16::from_ne_bytes([console.work_ram()[0], console.work_ram()[1]])
}

#[test]
fn the_z80_sees_a_change_of_memory_when_it_happens() {
    let cases = [
        ("bank", 0x08_0000, 0xA1_30F3, 9),
        ("battery memory", 0x20_0000, 0x20_0001, 0x55),
        ("work RAM", 0xFF_8000, 0xFF_8001, 0x55),
    ];
    for (name, bank, address, value) in cases {
        let counts = [6, 7, 8, 9].map(|delay| looks_until_a_change(bank, address, value, delay));
        // A pass takes 51 cycles of 15 clocks and two or three more for the bank.
        for pair in counts.windows(2) {
            let more = pair[1] - pair[0];
            assert!((255..270).contains(&more), "{name}: {counts:?}");
        }
    }
}

#[test]
fn sound_chips_stay_together_after_a_very_long_copy() {
    // Display and copies on, step 2, then 65,536 words of ROM to video memory; BRA *.
    #[rustfmt::skip]
    let program: [u16; 19] = [
        0x41F9, 0x00C0, 0x0004, 0x30BC, 0x8154, 0x30BC, 0x8F02, 0x20BC, 0x93FF, 0x94FF,
        0x20BC, 0x9500, 0x9600, 0x30BC, 0x9700, 0x20BC, 0x4000, 0x0080, 0x60FE,
    ];
    let mut rom = rom(0x2_0000);
    rom[1] = 0xFF;
    rom[6] = 2;
    for (at, word) in program.iter().enumerate() {
        rom[0x200 + at * 2..][..2].copy_from_slice(&word.to_be_bytes());
    }
    let mut console = MegaDrive::new(&rom).unwrap();
    let mut longest = 0;
    for _ in 0..5 {
        console.audio().clear();
        console.run_frame(&[0; MAX_PORTS], [Plugged::default(); 2], true, true);
        longest = longest.max(console.audio().len() / 2);
        assert!(console.bus.sound.chips().ym.samples.len() < 2);
    }
    assert!(longest > 8000, "{longest} samples");
}

//! DMA where memories, lines and sizes meet.

use crate::cartridge::Cartridge;
use crate::console::Console;
use crate::memory::{EWRAM, RAM_END};
use crate::test_programs::{both_ways, cartridge, console, set, word, STOP};

/// Starts channel 3 and lets it work.
fn transfer(m: &mut Console, from: u32, to: u32, control_and_count: u32) {
    let clock = m.time.clock;
    m.write_io32(0xD4, from, clock);
    m.write_io32(0xD8, to, clock);
    m.write_io32(0xDC, control_and_count, clock);
    m.run_frame(0, false);
}

#[test]
fn eeproms_answer_in_front_of_large_cartridges() {
    for size in [16 << 20, 24 << 20, 32 << 20] {
        let mut rom = cartridge(b"EEPROM_V124", &[STOP]);
        rom.resize(size, 0x77);
        let mut m = Console::new(&Cartridge::parse(&rom).unwrap());
        m.battery_ram()[..8].copy_from_slice(&[0xA5, 1, 2, 3, 4, 5, 6, 7]);
        // The command for block 0: 1, 1, 14 zeros, 0.
        let clock = m.time.clock;
        for i in 0..17 {
            m.write16(0x0200_0000 + 2 * i, u16::from(i < 2), clock);
        }
        transfer(&mut m, 0x0200_0000, 0x0DFF_FF00, 0x8000_0011);
        transfer(&mut m, 0x0DFF_FF00, 0x0200_0100, 0x8000_0044);
        let clock = m.time.clock;
        let block = (4..68).fold(0, |bits, i| {
            bits << 1 | u64::from(m.read16(0x0200_0100 + 2 * i, clock) & 1)
        });
        assert_eq!(block, 0xA501_0203_0405_0607, "{size:#x}");
        // In front of that a large cartridge goes on; a small one leaves it the whole region.
        let expected = match size >> 20 {
            16 => 1,
            24 => 0xFF7F,
            _ => 0x7777,
        };
        assert_eq!(m.read16(0x0DFF_FEFE, clock), expected, "{size:#x}");
    }
}

#[test]
fn a_size_changed_on_the_way_does_not_stop_time() {
    let mut m = console(b"", &[STOP]);
    let clock = m.time.clock;
    m.write_io32(0xD4, 0x0201_FFFA, clock);
    m.write_io32(0xD8, 0x0300_0000, clock);
    m.write_io32(0xDC, 0x9200_0008, clock); // 16 bits, at every VBlank
    m.write_io(0xDE, 0x9600, clock); // 32 bits
    m.next_event = 0;
    for _ in 0..100_000 {
        m.step();
    }
    assert!(m.time.clock > clock + 1_000_000);
}

/// Without wait states set, the first access to the third region is the fastest.
#[test]
fn every_region_and_size_can_be_read() {
    for from in [0x0800_0000, 0x0A00_0000, 0x0C01_FFF8, 0x0300_0000] {
        for control in [0x8000_0000, 0x8400_0000] {
            let mut m = console(b"", &[STOP]);
            transfer(&mut m, from, 0x0200_0000, control | 0x10);
            let clock = m.time.clock;
            let last = 15 * if control >> 26 & 1 != 0 { 4 } else { 2 };
            let expected = m.read16(from + last, clock);
            assert_eq!(m.read16(0x0200_0000 + last, clock), expected, "{from:#x}");
        }
    }
}

/// Where nothing can be read, the value moved last comes again.
#[test]
fn the_last_value_stays_in_the_channel() {
    for (control, expected) in [(0x8000_0002, 0x5678_5678), (0x8400_0001, 0x5678_1234)] {
        let mut m = console(b"", &[STOP]);
        let clock = m.time.clock;
        m.write32(0x0300_0000, 0x5678_1234, clock);
        transfer(&mut m, 0x0300_0000, 0x0200_0000, control);
        transfer(&mut m, 0, 0x0200_0010, 0x8400_0001);
        assert_eq!(word(&mut m, 0), 0x5678_1234);
        assert_eq!(word(&mut m, 0x10), expected);
    }
}

#[test]
fn a_picture_copied_while_it_is_shown_appears_line_by_line() {
    let code = [
        &[0xE3A0_1404][..], // MOV R1,#0x4000000
        &set(0, 0x0403),
        &[0xE1C1_00B0], // a bitmap of 16 bits
        &set(0, 0x0200_0000),
        &[0xE581_00D4],
        &set(0, 0x0600_0000),
        &[0xE581_00D8],
        &[0xE1D1_00B6, 0xE350_0014, 0x1AFF_FFFC], // until line 20
        &set(0, 0x8400_4B00),
        &[0xE581_00DC, STOP],
    ]
    .concat();
    let white_lines = both_ways(&code, 0).map(|mut m| {
        m.memory[EWRAM..RAM_END].fill(0xFF);
        [0; 3].map(|_| {
            m.run_frame(0, true);
            let column = m.picture().iter().skip(100).step_by(240);
            column.filter(|&&pixel| pixel == 0xFF_FFFF).count()
        })
    });
    assert_eq!(white_lines[0], white_lines[1]);
    // The beam is faster than the copy.
    assert!((21..140).contains(&white_lines[0][1]), "{white_lines:?}");
}

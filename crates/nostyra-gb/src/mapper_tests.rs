//! Banks as the processor finds them after writes to each kind of chip.

use nostyra_core_kit::SavedState;

use crate::console::Console;
use crate::test_programs::{console, state};

const KB: usize = 1024;

impl Console {
    fn poke(&mut self, address: u16, value: u8) {
        self.bus.write(address, value, self.bus.clock);
    }

    fn peek(&mut self, address: u16) -> u8 {
        self.bus.read(address, self.bus.clock)
    }

    /// Numbers of the ROM banks at 0x0000 and 0x4000.
    fn banks(&mut self) -> (u16, u16) {
        let mut number = |at| u16::from_le_bytes([self.peek(at), self.peek(at + 1)]);
        (number(0), number(0x4000))
    }

    fn banks_after(&mut self, writes: &[(u16, u8)]) -> (u16, u16) {
        for &(address, value) in writes {
            self.poke(address, value);
        }
        self.banks()
    }
}

#[test]
fn mbc1_replaces_bank_zero_and_moves_the_lower_half_in_mode_1() {
    let mut c = console(0x03, 3, false, 2048 * KB, &[]);
    assert_eq!(c.banks(), (0, 1));
    assert_eq!(c.banks_after(&[(0x2000, 0)]), (0, 1));
    assert_eq!(c.banks_after(&[(0x2000, 0xE5), (0x4000, 2)]), (0, 0x45));
    assert_eq!(c.banks_after(&[(0x2000, 0)]), (0, 0x41));
    assert_eq!(c.banks_after(&[(0x6000, 1)]), (0x40, 0x41));
}

#[test]
fn smaller_cartridges_ignore_upper_bank_bits() {
    let mut c = console(0x01, 0, false, 128 * KB, &[]);
    assert_eq!(c.banks_after(&[(0x2000, 0x0A)]), (0, 2));
    // The replacement of zero looks at all five bits.
    assert_eq!(c.banks_after(&[(0x2000, 0x10)]), (0, 0));
}

#[test]
fn battery_ram_opens_with_0x0a_and_has_banks() {
    let mut c = console(0x03, 3, false, 64 * KB, &[]);
    c.poke(0xA000, 1);
    assert_eq!(c.peek(0xA000), 0xFF, "closed");
    c.poke(0x0000, 0x0A);
    c.poke(0x6000, 1);
    for bank in 0..4 {
        c.poke(0x4000, bank);
        c.poke(0xA000, 0x10 + bank);
    }
    for bank in 0..4 {
        c.poke(0x4000, bank);
        assert_eq!(c.peek(0xA000), 0x10 + bank);
        assert_eq!(c.battery_ram()[usize::from(bank) * 8 * KB], 0x10 + bank);
    }
    c.poke(0x0000, 0);
    assert_eq!(c.peek(0xA000), 0xFF);
}

#[test]
fn mbc2_has_half_bytes_and_tells_registers_apart_by_an_address_bit() {
    let mut c = console(0x06, 0, false, 256 * KB, &[]);
    assert_eq!(c.banks_after(&[(0x2100, 7)]), (0, 7));
    assert_eq!(
        c.banks_after(&[(0x2000, 9)]),
        (0, 7),
        "that is the RAM switch"
    );
    assert_eq!(c.banks_after(&[(0x2100, 0)]), (0, 1));
    c.poke(0x0000, 0x0A);
    c.poke(0xA000, 0x35);
    c.poke(0xA001, 0x3C);
    assert_eq!([c.peek(0xA000), c.peek(0xA001)], [0xF5, 0xFC]);
    assert_eq!(c.peek(0xA200), 0xF5, "repeats every 512");
    assert_eq!(c.battery_ram().len(), 256);
    assert_eq!(c.battery_ram()[0], 0xC5);
}

#[test]
fn mbc3_shows_its_clock_in_place_of_ram() {
    let mut c = console(0x10, 3, false, 512 * KB, &[]);
    assert_eq!(c.banks_after(&[(0x2000, 0x1F)]), (0, 0x1F));
    assert_eq!(c.banks_after(&[(0x2000, 0)]), (0, 1));
    c.poke(0x0000, 0x0A);
    c.poke(0x4000, 0x08);
    c.poke(0xA000, 33);
    c.poke(0x6000, 0);
    c.poke(0x6000, 1);
    assert_eq!(c.peek(0xA000), 33);
    c.poke(0x4000, 0);
    c.poke(0xA000, 0x77);
    assert_eq!(c.peek(0xA000), 0x77);
    c.poke(0x4000, 0x08);
    assert_eq!(c.peek(0xA000), 33);
    assert_eq!(c.clock_memory().len(), 48);
}

#[test]
fn mbc5_has_nine_bank_bits_and_a_bank_zero() {
    let mut c = console(0x1B, 4, false, 8192 * KB, &[]);
    assert_eq!(c.banks_after(&[(0x2000, 0)]), (0, 0));
    assert_eq!(c.banks_after(&[(0x2000, 0x34), (0x3000, 1)]), (0, 0x134));
    c.poke(0x0000, 0x0A);
    for bank in [0, 15] {
        c.poke(0x4000, bank);
        c.poke(0xA123, bank + 1);
        assert_eq!(
            c.battery_ram()[usize::from(bank) * 8 * KB + 0x123],
            bank + 1
        );
    }
}

#[test]
fn the_motor_bit_of_rumble_cartridges_is_no_ram_bank() {
    let mut c = console(0x1E, 3, false, 64 * KB, &[]);
    c.poke(0x0000, 0x0A);
    c.poke(0x4000, 0x0A);
    c.poke(0xA000, 0x55);
    assert_eq!(c.battery_ram()[2 * 8 * KB], 0x55);
}

#[test]
fn hudson_chips_switch_banks_too() {
    let mut c = console(0xFF, 3, false, 512 * KB, &[]);
    assert_eq!(c.banks_after(&[(0x2000, 0x12)]), (0, 0x12));
    c.poke(0x4000, 1);
    c.poke(0xA000, 0x66);
    assert_eq!(c.battery_ram()[8 * KB], 0x66, "RAM needs no switch");
    // The infrared receiver in place of RAM sees nothing.
    c.poke(0x0000, 0x0E);
    assert_eq!(c.peek(0xA000), 0xC0);

    let mut c = console(0xFE, 3, false, 512 * KB, &[]);
    assert_eq!(c.banks_after(&[(0x2000, 0x1A)]), (0, 0x1A));
    c.poke(0x0000, 0x0A);
    c.poke(0xA000, 0x67);
    assert_eq!(c.battery_ram()[0], 0x67);
}

#[test]
fn reset_restores_the_banks_and_keeps_battery_ram() {
    let mut c = console(0x1B, 3, true, 512 * KB, &[]);
    c.poke(0x0000, 0x0A);
    c.poke(0xA000, 0x42);
    assert_eq!(c.banks_after(&[(0x2000, 9)]), (0, 9));
    c.reset();
    assert_eq!(c.banks(), (0, 1));
    assert_eq!(c.peek(0xA000), 0xFF);
    assert_eq!(c.battery_ram()[0], 0x42);
}

type Block = (u32, usize, *const u8);

fn memory_map(c: &mut Console) -> Vec<Block> {
    let mut blocks = Vec::new();
    c.memory_map(&mut |start, ram| blocks.push((start, ram.len(), ram.as_ptr())));
    blocks
}

/// What the memory map has at an address.
fn mapped(c: &mut Console, address: u32) -> Option<u8> {
    let mut found = None;
    c.memory_map(&mut |start, ram| {
        let at = address.checked_sub(start).map(|at| at as usize);
        found = found.or(at.and_then(|at| ram.get(at).copied()));
    });
    found
}

/// The addresses of rcheevos (`consoleinfo.c`): a bank has the same one whichever bank the
/// program sees.
#[test]
fn the_memory_map_gives_every_bank_its_own_address() {
    // MBC5 with 32 KiB of RAM.
    let mut c = console(0x1B, 3, true, 128 * KB, &[]);
    c.poke(0x0000, 0x0A);
    for bank in 0..4 {
        c.poke(0x4000, bank);
        c.poke(0xA123, 0x40 | bank);
    }
    c.poke(0xC123, 0x50);
    for bank in 1..8 {
        c.poke(0xFF70, bank);
        c.poke(0xD123, 0x50 | bank);
    }
    c.poke(0xFF80, 0x60);
    c.poke(0xFFFE, 0x61);
    let ram = [0xA123, 0x1_6123, 0x1_8123, 0x1_A123, 0x1_C123];
    let found = ram.map(|address| mapped(&mut c, address));
    assert_eq!(
        found,
        [Some(0x40), Some(0x41), Some(0x42), Some(0x43), None]
    );
    let work = [0xC123, 0xD123, 0x1_0123, 0x1_1123, 0x1_5123];
    let found = work.map(|address| mapped(&mut c, address));
    assert_eq!(found, [0x50, 0x51, 0x52, 0x53, 0x57].map(Some));
    let high = [0xFF80, 0xFFFE].map(|address| mapped(&mut c, address));
    assert_eq!(high, [0x60, 0x61].map(Some));

    // A Game Boy without cartridge RAM.
    let mut c = console(0, 0, false, 32 * KB, &[]);
    let blocks = memory_map(&mut c).into_iter();
    let places: Vec<_> = blocks.map(|(start, size, _)| (start, size)).collect();
    let expected = [
        (0x0000, 0x4000),
        (0x4000, 0x4000),
        (0x8000, 0x2000),
        (0xC000, 0x1000),
        (0xD000, 0x1000),
        (0xFE00, 160),
        (0xFF00, 128),
        (0xFFFF, 1),
        (0xFF80, 127),
    ];
    assert_eq!(places, expected);
}

/// Achievements must not see a different bank whenever the game chooses one.
#[test]
fn mapped_rom_is_the_first_two_banks() {
    let numbers = |c: &mut Console| [0x0000, 0x4000, 0x7FFF].map(|address| mapped(c, address));
    let ends = [(0x7FFF, &[0x71][..]), (0x1_FFFF, &[0x72])];
    // Without a chip, MBC1, MBC2, MBC3, MBC5, MBC7, HuC3, HuC1.
    for kind in [0x00, 0x01, 0x05, 0x11, 0x19, 0x22, 0xFE, 0xFF] {
        let mut c = console(kind, 0, false, 128 * KB, &ends);
        assert_eq!(c.banks(), (0, 1), "type {kind:#X}");
        let first = [Some(0), Some(1), Some(0x71)];
        assert_eq!(numbers(&mut c), first, "type {kind:#X}");
        c.poke(0x2100, 7);
        assert_eq!(c.banks(), (0, if kind == 0 { 1 } else { 7 }));
        assert_eq!(numbers(&mut c), first, "type {kind:#X}, another bank");
        c.reset();
        assert_eq!(numbers(&mut c), first, "type {kind:#X}, reset");
    }
}

/// MMM01 begins with the menu in its last two banks, but mGBA shows the beginning of the
/// file for it, too. That is the menu only if the file has it there.
#[test]
fn mapped_rom_of_a_collection_is_the_beginning_of_the_file() {
    let logo: &[u8] = &[0xCE, 0xED, 0x66, 0x66];
    for menu in [96 * KB, 0] {
        let parts = [(menu + 0x104, logo), (menu + 0x147, &[0x0B][..])];
        let mut c = console(0, 0, false, 128 * KB, &parts);
        let numbers = |c: &mut Console| [0x0000, 0x4000].map(|address| mapped(c, address));
        assert_eq!(c.banks().0, if menu == 0 { 0 } else { 6 }, "what runs");
        assert_eq!(numbers(&mut c), [Some(0), Some(1)]);
        // Bank 2 as the first one of a game, then the lock.
        c.poke(0x2000, 2);
        c.poke(0x0000, 0x40);
        assert_eq!(numbers(&mut c), [Some(0), Some(1)]);
    }
}

#[test]
fn mapped_video_memory_is_bank_0() {
    let mut c = console(0x1B, 3, true, 128 * KB, &[]);
    c.poke(0xFF40, 0);
    for bank in [0, 1] {
        c.poke(0xFF4F, bank);
        c.poke(0x8000, 0x10 | bank);
        c.poke(0x9FFF, 0x20 | bank);
        c.poke(0xFE00 + u16::from(bank) * 159, 0x30 | bank);
    }
    assert_eq!((c.peek(0x8000), c.peek(0x9FFF)), (0x11, 0x21));
    let video = [0x8000, 0x9FFF].map(|address| mapped(&mut c, address));
    assert_eq!(video, [0x10, 0x20].map(Some));
    let sprites = [0xFE00, 0xFE9F, 0xFEA0].map(|address| mapped(&mut c, address));
    assert_eq!(sprites, [Some(0x30), Some(0x31), None]);
}

#[test]
fn mapped_memory_does_not_move() {
    let mut c = console(0x1B, 3, true, 128 * KB, &[]);
    let blocks = memory_map(&mut c);
    c.run_frame(0, true);
    // Other banks of ROM, cartridge RAM, video memory and work RAM.
    for (address, value) in [(0x2000, 5), (0x4000, 2), (0xFF4F, 1), (0xFF70, 6)] {
        c.poke(address, value);
    }
    assert!(memory_map(&mut c) == blocks, "after other banks");
    let saved = state(&mut c);
    c.poke(0xFF40, 0);
    c.poke(0xFF4F, 0);
    c.poke(0x8000, 0x55);
    assert_eq!(mapped(&mut c, 0x8000), Some(0x55));
    c.reset();
    assert!(memory_map(&mut c) == blocks, "after a reset");
    assert_eq!(mapped(&mut c, 0x8000), Some(0));
    c.run_frame(0, true);
    assert!(c.load_state(&saved));
    assert!(memory_map(&mut c) == blocks, "after loading a state");
}

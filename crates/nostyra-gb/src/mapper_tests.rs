//! Banks as the processor finds them after writes to each kind of chip.

use crate::console::Console;
use crate::test_programs::console;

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

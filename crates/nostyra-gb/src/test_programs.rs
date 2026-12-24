//! Small cartridges for tests.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::SavedState;

use crate::cartridge::{Cartridge, ROM_BANK};
use crate::console::Console;

/// Where programs begin.
pub const START: usize = 0x150;

/// A cartridge with this type and RAM size in its header. The first two bytes of every ROM
/// bank hold its number; `parts` are copied in after that.
pub fn cartridge(kind: u8, ram: u8, color: bool, size: usize, parts: &[(usize, &[u8])]) -> Vec<u8> {
    let mut rom = vec![0; size];
    for (number, bank) in rom.chunks_mut(ROM_BANK).enumerate() {
        bank[..2].copy_from_slice(&(number as u16).to_le_bytes());
    }
    // JP START, and a program that does nothing.
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, START as u8, 0x01]);
    rom[START..START + 2].copy_from_slice(&[0x18, 0xFE]);
    (rom[0x143], rom[0x147], rom[0x149]) = (if color { 0x80 } else { 0 }, kind, ram);
    for (at, bytes) in parts {
        rom[*at..at + bytes.len()].copy_from_slice(bytes);
    }
    rom
}

pub fn console(kind: u8, ram: u8, color: bool, size: usize, parts: &[(usize, &[u8])]) -> Console {
    let rom = cartridge(kind, ram, color, size, parts);
    Console::new(&Cartridge::parse(&rom).unwrap())
}

pub fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

pub struct Random(pub u32);

impl Random {
    pub fn below(&mut self, limit: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 12) % limit
    }

    pub fn byte(&mut self) -> u8 {
        self.below(256) as u8
    }
}

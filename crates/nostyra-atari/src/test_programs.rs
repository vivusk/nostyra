//! Small programs for the tests, and what runs them.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::{Content, Input, Machine, Outputs};

use crate::cart2600::Scheme;
use crate::console2600::Console2600;
use crate::console7800::Console7800;
use crate::libretro_core::Console;

pub const ALL: Outputs = Outputs {
    video: true,
    audio: true,
};

/// 4 KiB for the 2600 with the code at $F000.
pub fn rom_2600(code: &[u8]) -> Vec<u8> {
    let mut rom = vec![0xEA; 0x1000];
    rom[..code.len()].copy_from_slice(code);
    rom[0xFFA..].copy_from_slice(&[0, 0xF0, 0, 0xF0, 0, 0xF0]);
    rom
}

/// 48 KiB for the 7800 with the code at $F000 and the interrupt's handler at $F800.
pub fn rom_7800(code: &[u8], handler: &[u8]) -> Vec<u8> {
    let mut rom = vec![0; 0xC000];
    rom[0xB000..][..code.len()].copy_from_slice(code);
    rom[0xB800..][..handler.len()].copy_from_slice(handler);
    rom[0xBFF8..].copy_from_slice(&[0xFF, 0x47, 0, 0xF8, 0, 0xF0, 0, 0xF0]);
    rom
}

pub fn load(rom: &[u8], name: &str) -> Option<Console> {
    let content = Content {
        data: rom,
        path: Some(name),
    };
    Console::load(&content, &|_| None)
}

pub fn console_2600(rom: &[u8], scheme: Scheme) -> Console {
    Console::Atari2600(Box::new(Console2600::with_scheme(rom, scheme)), Vec::new())
}

pub fn play(console: &mut Console, frames: usize) {
    for _ in 0..frames {
        console.audio().clear();
        console.step(&Input::NONE, ALL);
    }
}

pub fn atari_2600(console: &mut Console) -> &mut Console2600 {
    match console {
        Console::Atari2600(console, _) => console,
        Console::Atari7800(_) => panic!("a 7800"),
    }
}

pub fn atari_7800(console: &mut Console) -> &mut Console7800 {
    match console {
        Console::Atari7800(console) => console,
        Console::Atari2600(..) => panic!("a 2600"),
    }
}

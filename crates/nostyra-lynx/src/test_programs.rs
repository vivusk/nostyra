//! Small programs for tests, put into memory without a cartridge.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::SavedState;

use crate::cartridge::Content;
use crate::console::Console;

/// Where programs begin.
pub const START: u16 = 0x0200;

/// A console that runs `program`, with `parts` elsewhere in memory.
pub fn console(program: &[u8], parts: &[(u16, &[u8])]) -> Console {
    let mut file = vec![0x80, 0x08];
    file.extend(START.to_be_bytes());
    file.extend((10 + program.len() as u16).to_be_bytes());
    file.extend(b"BS93");
    file.extend(program);
    let mut console = Console::new(Content::parse(&file).unwrap());
    for (at, bytes) in parts {
        console.work_ram()[usize::from(*at)..][..bytes.len()].copy_from_slice(bytes);
    }
    console
}

/// `LDA #value`, `STA address`.
pub fn store(program: &mut Vec<u8>, address: u16, value: u8) {
    let [low, high] = address.to_le_bytes();
    program.extend([0xA9, value, 0x8D, low, high]);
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

    pub fn chance(&mut self, one_in: u32) -> bool {
        self.below(one_in) == 0
    }
}

/// How many random cases a test tries: `NOSTYRA_LYNX_SEEDS`, or `usual`.
pub fn seeds(usual: u32) -> u32 {
    std::env::var("NOSTYRA_LYNX_SEEDS")
        .ok()
        .and_then(|seeds| seeds.parse().ok())
        .unwrap_or(usual)
}

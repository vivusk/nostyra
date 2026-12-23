//! Where the DSP family's data and status registers appear.
//!
//! LoROM boards up to 1 MiB decode banks $20-$3F (split at $C000), bigger ones banks
//! $60-$6F (split at $4000); HiROM boards use $6000-$7FFF in banks $00-$1F.

use crate::cartridge::{Cartridge, Mapping};
use crate::memory_map::{DspPort, MemoryMap};

/// The chips answer faster than the CPU can ask: they are always ready.
const READY: u8 = 0x80;

pub fn map_pages(map: &mut MemoryMap, cart: &Cartridge) {
    let big = cart.rom.len() > 1 << 20;
    let (banks, data, status) = match (cart.mapping, big) {
        (Mapping::LoRom, false) => (0x20..0x40, 0x8..0xC, 0xC..0x10),
        (Mapping::LoRom, true) => (0x60..0x70, 0x0..0x4, 0x4..0x8),
        _ => (0x00..0x20, 0x6..0x7, 0x7..0x8),
    };
    for bank in banks {
        for mirror in [0, 0x80] {
            let base = (bank | mirror) << 4;
            for page in data.clone() {
                map.map_dsp_page(base | page, DspPort::Data);
            }
            for page in status.clone() {
                map.map_dsp_page(base | page, DspPort::Status);
            }
        }
    }
}

pub fn read(port: DspPort, data: impl FnOnce() -> u8) -> Option<u8> {
    Some(match port {
        DspPort::Data => data(),
        DspPort::Status => READY,
    })
}

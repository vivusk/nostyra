//! S-DD1: decompresses graphics on the fly during DMA, and banks a big ROM.

use crate::memory_map::MemoryMap;
use crate::state_codec::state_fields;

#[derive(Default)]
pub struct Sdd1 {
    /// Channels allowed to decompress, and channels armed for their next transfer.
    enabled: u8,
    armed: u8,
    /// 1 MiB ROM block of banks $C0-$CF, $D0-$DF, $E0-$EF and $F0-$FF.
    banks: [u8; 4],
}

state_fields!(Sdd1: enabled, armed, banks);

impl Sdd1 {
    pub fn reset(&mut self, map: &mut MemoryMap) {
        *self = Self {
            banks: [0, 1, 2, 3],
            ..Self::default()
        };
        self.map_banks(map);
    }

    pub fn map_banks(&self, map: &mut MemoryMap) {
        for page in 0..0x400 {
            let block = usize::from(self.banks[page >> 8] & 7);
            let clocks = map.rom_clocks(0xC00);
            map.map_rom_page(0xC00 + page, block << 20 | (page & 0xFF) << 12, clocks);
        }
    }

    pub fn read(&self, offset: u16) -> Option<u8> {
        match offset {
            0x4800 => Some(self.enabled),
            0x4801 => Some(self.armed),
            0x4804..=0x4807 => Some(self.banks[usize::from(offset & 3)]),
            _ => None,
        }
    }

    pub fn write(&mut self, map: &mut MemoryMap, offset: u16, value: u8) -> bool {
        match offset {
            0x4800 => self.enabled = value,
            0x4801 => self.armed = value,
            0x4804..=0x4807 => {
                self.banks[usize::from(offset & 3)] = value;
                self.map_banks(map);
            }
            _ => return false,
        }
        true
    }

    /// Whether this channel's transfer is compressed; arming lasts for one transfer.
    pub fn start_dma(&mut self, channel: usize) -> bool {
        let bit = 1 << channel;
        let armed = self.enabled & self.armed & bit != 0;
        if armed {
            self.armed &= !bit;
        }
        armed
    }
}

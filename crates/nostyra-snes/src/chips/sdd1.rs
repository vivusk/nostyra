//! S-DD1: decompresses graphics on the fly during DMA, and banks a big ROM.

use std::collections::VecDeque;

use crate::chips::sdd1_decoder::Decoder;
use crate::memory_map::MemoryMap;
use crate::state_codec::state_fields;

/// Transfers remembered, and most bytes they may take together.
const MOST_KEPT: usize = 256;
const MOST_KEPT_BYTES: usize = 1 << 20;
/// Banks from here on show the ROM in blocks of 1 MiB.
const FIRST_ROM_BLOCK: u32 = 0xC0_0000;

/// The decompressed data of one transfer.
pub struct Unpacked {
    /// Its place in the ROM, if the compressed data lies in one block.
    source: Option<u32>,
    data: Vec<u8>,
    at: usize,
}

impl Unpacked {
    /// The next `count` bytes.
    pub fn take(&mut self, count: usize) -> &[u8] {
        let start = self.at;
        self.at += count;
        self.data.get(start..self.at).unwrap_or_default()
    }

    pub fn next(&mut self) -> u8 {
        self.take(1).first().copied().unwrap_or(0)
    }
}

#[derive(Default)]
pub struct Sdd1 {
    /// Channels allowed to decompress, and channels armed for their next transfer.
    enabled: u8,
    armed: u8,
    /// 1 MiB ROM block of banks $C0-$CF, $D0-$DF, $E0-$EF and $F0-$FF.
    banks: [u8; 4],
    /// Recent transfers, latest last. Games send the same graphics again and again, and
    /// what comes out of a ROM address never changes.
    kept: VecDeque<Unpacked>,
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

    /// Decompresses `count` bytes, or finds them again. `keep` takes them back.
    pub fn unpack(&mut self, map: &MemoryMap, address: u32, count: usize) -> Unpacked {
        let block = usize::from(self.banks[(address >> 20 & 3) as usize] & 7);
        let source =
            (address >= FIRST_ROM_BLOCK).then_some((block as u32) << 20 | address & 0xF_FFFF);
        let known = |kept: &Unpacked| kept.source == source && kept.data.len() >= count;
        if source.is_some() {
            if let Some(index) = self.kept.iter().rposition(known) {
                if let Some(mut found) = self.kept.remove(index) {
                    found.at = 0;
                    return found;
                }
            }
        }
        let mut decoder = Decoder::new(map, address);
        let data = (0..count).map(|_| decoder.next(map)).collect();
        // Behind the block's end comes whatever another register says.
        let in_block = decoder.address() >> 20 == address >> 20;
        Unpacked {
            source: source.filter(|_| in_block),
            data,
            at: 0,
        }
    }

    pub fn keep(&mut self, unpacked: Unpacked) {
        if unpacked.source.is_none() {
            return;
        }
        self.kept.push_back(unpacked);
        let mut bytes: usize = self.kept.iter().map(|kept| kept.data.len()).sum();
        while bytes > MOST_KEPT_BYTES || self.kept.len() > MOST_KEPT {
            let Some(oldest) = self.kept.pop_front() else {
                return;
            };
            bytes -= oldest.data.len();
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cartridge::Cartridge;

    #[test]
    fn a_transfer_found_again_is_the_same_and_follows_the_banks() {
        let rom: Vec<u8> = (0..2usize << 20)
            .map(|at| ((at * 73) ^ (at >> 9) ^ (at >> 20)) as u8)
            .collect();
        let mut map = MemoryMap::new(&Cartridge::parse(&rom, |_| None).unwrap());
        let mut chip = Sdd1::default();
        let mut transfer = |block: u8, count: usize| {
            chip.write(&mut map, 0x4804, block);
            let mut unpacked = chip.unpack(&map, 0xC0_1000, count);
            let data = unpacked.take(count).to_vec();
            chip.keep(unpacked);
            data
        };
        let first = transfer(0, 300);
        let other = transfer(1, 300);
        assert_ne!(first, other);
        assert_eq!(transfer(0, 300), first);
        assert_eq!(transfer(0, 100), first[..100]);
        assert_eq!(transfer(0, 500)[..300], first);
        assert_eq!(transfer(1, 300), other);
    }
}

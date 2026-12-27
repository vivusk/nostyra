//! Memory behind page tables. Nearly every game uses the fixed windows at 0x8000_0000 and
//! 0xC000_0000 only; a few map a piece of their own elsewhere, and find it here.
//!
//! After the PowerPC's "Programming Environments" manual, chapter 7. A page that is not
//! there raises no exception: no game has been seen that waits for one.

use crate::console::Console;
use crate::model::place_of;

const PAGE: u32 = 0x1000;
const KEPT: usize = 64;
/// Where the tables are.
pub const TABLES: u32 = 25;

/// Pages found lately: the page's address with a mark, and its place in memory.
pub struct Pages([(u32, u32); KEPT]);

impl Pages {
    pub fn new() -> Self {
        Self([(0, 0); KEPT])
    }

    /// The tables or the segments changed.
    pub fn forget(&mut self) {
        *self = Self::new();
    }
}

impl Console {
    /// The place in memory of an address that is in no fixed window.
    pub fn page(&mut self, at: u32) -> Option<u32> {
        let (page, kept) = (at & !(PAGE - 1), at / PAGE % KEPT as u32);
        let (tag, mut place) = self.pages.0[kept as usize];
        if tag != page | 1 {
            place = self.look_up(at)?;
            self.pages.0[kept as usize] = (page | 1, place);
        }
        Some(place | at & (PAGE - 1))
    }

    fn look_up(&self, at: u32) -> Option<u32> {
        let segment = self.cpu.sr[(at >> 28) as usize];
        if segment >> 31 != 0 {
            return None;
        }
        let tables = self.cpu.spr[TABLES as usize];
        let id = segment & 0x00FF_FFFF;
        let hash = id & 0x7_FFFF ^ at >> 12 & 0xFFFF;
        for (second, hash) in [(0, hash), (0x40, !hash)] {
            let group = tables & 0xFFFF_0000 | (hash >> 10 & tables & 0x1FF) << 16;
            let group = place_of(group | (hash & 0x3FF) << 6);
            let wanted = 1 << 31 | id << 7 | second | at >> 22 & 0x3F;
            let entries = self.ram.get(group..group + 64)?.as_chunks::<4>().0;
            for entry in entries.as_chunks::<2>().0 {
                if u32::from_be_bytes(entry[0]) == wanted {
                    let place = u32::from_be_bytes(entry[1]) & !(PAGE - 1);
                    return Some(place).filter(|place| place_of(*place) < self.ram.len());
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::msr;

    #[test]
    fn a_page_is_found_by_either_hash() {
        let mut console = Console::new();
        console.cpu.msr = msr::DR;
        console.cpu.spr[TABLES as usize] = 0x0010_0000;
        console.cpu.sr[2] = 0x123;
        console.write32(0x8000_5010, 0xCAFE_F00D);
        console.write32(0x8000_6010, 0xBEEF_BEEF);
        for (at, second, place) in [
            (0x2380_1010u32, false, 0x5000u32),
            (0x2380_2010, true, 0x6000),
        ] {
            let hash = 0x123 ^ (at >> 12 & 0xFFFF);
            let hash = if second { !hash } else { hash };
            // The third entry of its group.
            let entry = 0x8010_0000 + ((hash & 0x3FF) << 6) + 16;
            let mark = u32::from(second) << 6;
            console.write32(entry, 1 << 31 | 0x123 << 7 | mark | at >> 22 & 0x3F);
            console.write32(entry + 4, place | 2);
        }
        assert_eq!(console.read32(0x2380_1010), 0xCAFE_F00D);
        assert_eq!(console.read32(0x2380_2010), 0xBEEF_BEEF);
        console.write16(0x2380_1012, 0x1234);
        assert_eq!(console.read32(0x8000_5010), 0xCAFE_1234);
        assert_eq!(console.page(0x2380_3010), None);
        console.cpu.sr[2] = 0;
        console.pages.forget();
        assert_eq!(console.page(0x2380_1010), None);
    }
}

//! All memory in one block, and where each processor finds it.
//!
//! Tables with one entry per 4 KiB lead from an address to a place in the block and hold the
//! time an access takes. What has no entry (registers, mostly) goes the slow way in `bus`.

use std::ops::Range;

use crate::vram::Vram;

pub const MAIN: usize = 0;
pub const MAIN_SIZE: usize = 4 << 20;
/// Can be given to either processor in halves.
pub const SHARED: usize = 0x40_0000;
pub const SHARED_SIZE: usize = 0x8000;
/// The ARM7's own.
pub const WORK7: usize = 0x41_0000;
pub const WORK7_SIZE: usize = 0x1_0000;
/// Tightly coupled memory of the ARM9, for code and for data.
pub const ITCM: usize = 0x42_0000;
pub const ITCM_SIZE: usize = 0x8000;
pub const DTCM: usize = 0x42_8000;
pub const DTCM_SIZE: usize = 0x4000;
pub const PALETTES: usize = 0x42_C000;
pub const OAM: usize = 0x42_D000;
/// Our own start-up and interrupt code; see `bios`.
pub const BIOS9: usize = 0x42_E000;
pub const BIOS7: usize = 0x43_0000;
pub const VRAM: usize = 0x44_0000;
pub const VRAM_SIZE: usize = 0xA_4000;
pub const USED: usize = VRAM + VRAM_SIZE;
/// 16 KiB of zeros: what the 2D units see where there is no memory.
pub const EMPTY: usize = 0x50_0000;
/// Copies of video memory where banks lie on top of each other; see `vram`.
pub const MERGED: usize = 0x50_4000;
/// A power of two, so that places can be masked instead of checked.
pub const SIZE: usize = 8 << 20;

const PAGE_BITS: u32 = 12;
const PAGES: usize = 1 << (32 - PAGE_BITS);
/// An entry of a table: this bit, the place, and the additional time for an access of 32
/// bits (from bit 6) and of 16 or 8 bits (from bit 0).
const MAPPED: u32 = 1 << 31;
/// Video memory ignores writes of single bytes.
const NO_BYTES: u32 = 1 << 24;
const PLACE: u32 = (SIZE as u32 - 1) & !0xFFF;

/// This many bytes share a mark.
pub const MARK_BITS: u32 = 4;
/// Marks: what is lost when something is written there.
pub const CODE: [u8; 2] = [1, 2];
pub const TEXTURE: u8 = 4;

/// Additional time in cycles of 67 MHz.
#[derive(Clone, Copy)]
struct Wait {
    half: u32,
    word: u32,
}

impl Wait {
    const NONE: Self = Self { half: 0, word: 0 };
    /// Main memory through the ARM9's cache. The cache itself is not emulated; this is what
    /// the misses come to on average: filling a line takes about 48 cycles, and with 4 KiB
    /// roughly every sixteenth access needs one. Thirteen games load as fast as on other
    /// emulators with it. With less, a game that unpacks files while it draws
    /// (Phantom Hourglass) gets ahead of itself and shows a garbled name.
    const CACHED: Self = Self { half: 3, word: 3 };

    const fn entry(self) -> u32 {
        self.half | self.word << 6
    }
}

pub struct Memory {
    pub bytes: Box<[u8; SIZE]>,
    /// Memory that somebody has decoded; see [`CODE`] and [`TEXTURE`].
    pub marks: Box<[u8; SIZE >> MARK_BITS]>,
    reads: [Box<[u32; PAGES]>; 2],
    writes: [Box<[u32; PAGES]>; 2],
    /// The only entries that are being changed.
    window: Range<usize>,
    pub map: Map,
}

/// What decides who finds what where.
#[derive(Clone, PartialEq, Debug)]
pub struct Map {
    /// WRAMCNT.
    pub shared: u8,
    /// Sizes in bytes, 0 if switched off.
    pub itcm: u32,
    pub dtcm_base: u32,
    pub dtcm: u32,
    /// Main memory by 4 KiB: whether the ARM9 keeps it in its data cache.
    pub cached: [u64; 64],
}

nostyra_core_kit::state_fields!(Map: shared, itcm, dtcm_base, dtcm, cached);

pub fn zeroed<T: Copy + Default, const N: usize>() -> Box<[T; N]> {
    match vec![T::default(); N].into_boxed_slice().try_into() {
        Ok(array) => array,
        Err(_) => unreachable!("the vector has N elements"),
    }
}

impl Memory {
    pub fn new() -> Self {
        Self {
            bytes: zeroed(),
            marks: zeroed(),
            reads: [zeroed(), zeroed()],
            writes: [zeroed(), zeroed()],
            window: 0..PAGES,
            map: Map {
                shared: 0,
                itcm: 0,
                dtcm_base: 0,
                dtcm: 0,
                cached: [0; 64],
            },
        }
    }

    /// The place of an address in plain memory.
    pub fn place(&self, side: usize, address: u32) -> Option<usize> {
        let entry = self.reads[side & 1][(address >> PAGE_BITS) as usize];
        (entry & MAPPED != 0).then_some(((entry & PLACE) | address & 0xFFF) as usize)
    }

    /// Reads from plain memory: the bytes and the additional time. The address is aligned
    /// down.
    #[inline(always)]
    pub fn load<const SIDE: usize, const N: usize>(&self, address: u32) -> Option<([u8; N], u64)> {
        let entry = self.reads[SIDE & 1][(address >> PAGE_BITS) as usize];
        if entry & MAPPED == 0 {
            return None;
        }
        let place = ((entry & PLACE) | address & 0xFFF) as usize;
        let wait = if N == 4 { entry >> 6 } else { entry } & 63;
        Some((self.get(place), wait.into()))
    }

    /// Writes to plain memory that nobody has marked; gives the additional time.
    #[inline(always)]
    pub fn store<const SIDE: usize, const N: usize>(
        &mut self,
        address: u32,
        value: [u8; N],
    ) -> Option<u64> {
        let entry = self.writes[SIDE & 1][(address >> PAGE_BITS) as usize];
        let forbidden = if N == 1 { NO_BYTES } else { 0 };
        if entry & (MAPPED | forbidden) != MAPPED {
            return None;
        }
        let place = ((entry & PLACE) | address & 0xFFF) as usize;
        if self.marks[(place & (SIZE - 1)) >> MARK_BITS] != 0 {
            return None;
        }
        self.set(place, value);
        let wait = if N == 4 { entry >> 6 } else { entry } & 63;
        Some(wait.into())
    }

    /// Where a write goes, and the additional time.
    pub fn write_place<const N: usize>(&self, side: usize, address: u32) -> Option<(usize, u64)> {
        let entry = self.writes[side & 1][(address >> PAGE_BITS) as usize];
        let forbidden = if N == 1 { NO_BYTES } else { 0 };
        let place = ((entry & PLACE) | address & 0xFFF & !(N as u32 - 1)) as usize;
        let wait = if N == 4 { entry >> 6 } else { entry } & 63;
        (entry & (MAPPED | forbidden) == MAPPED).then_some((place, wait.into()))
    }

    #[inline(always)]
    pub fn get<const N: usize>(&self, place: usize) -> [u8; N] {
        self.bytes.as_chunks::<N>().0[(place & (SIZE - 1)) / N]
    }

    #[inline(always)]
    pub fn set<const N: usize>(&mut self, place: usize, value: [u8; N]) {
        self.bytes.as_chunks_mut::<N>().0[(place & (SIZE - 1)) / N] = value;
    }

    #[inline(always)]
    pub fn half(&self, place: usize) -> u16 {
        u16::from_le_bytes(self.get(place))
    }

    #[inline(always)]
    pub fn word(&self, place: usize) -> u32 {
        u32::from_le_bytes(self.get(place))
    }

    pub fn mark(&mut self, place: usize, size: usize, mark: u8) {
        let last = (place + size.max(1) - 1).min(SIZE - 1) >> MARK_BITS;
        for known in &mut self.marks[place >> MARK_BITS..=last] {
            *known |= mark;
        }
    }

    /// Fills a table from `address` on with `size` bytes from `place` on. With `place` `None`
    /// there is nothing.
    fn fill(&mut self, side: usize, address: u32, size: u32, place: Option<usize>, wait: Wait) {
        self.fill_table(side, address, size, place, wait, false);
        self.fill_table(side, address, size, place, wait, true);
    }

    fn fill_table(
        &mut self,
        side: usize,
        address: u32,
        size: u32,
        place: Option<usize>,
        wait: Wait,
        writes: bool,
    ) {
        let tables = if writes {
            &mut self.writes
        } else {
            &mut self.reads
        };
        let first = (address >> PAGE_BITS) as usize;
        let pages = (size >> PAGE_BITS) as usize;
        let within = first.max(self.window.start)..(first + pages).min(self.window.end);
        for page in within {
            tables[side & 1][page] = place.map_or(0, |place| {
                MAPPED | (place + ((page - first) << PAGE_BITS)) as u32 | wait.entry()
            });
        }
    }

    /// Repeats `size` bytes from `place` on until `end`.
    fn repeat(&mut self, side: usize, from: u32, end: u32, size: u32, place: usize, wait: Wait) {
        for address in (from..end).step_by(size as usize) {
            self.fill(side, address, size, Some(place), wait);
        }
    }

    /// The addresses of the pages in a range whose entries are being changed.
    fn changing(&self, range: Range<u32>) -> impl Iterator<Item = u32> + use<> {
        let [first, end] = [range.start, range.end].map(|address| (address >> PAGE_BITS) as usize);
        let pages = first.max(self.window.start)..end.min(self.window.end);
        pages.map(|page| (page as u32) << PAGE_BITS)
    }

    /// Works all tables out anew.
    pub fn map_all(&mut self, vram: &Vram) {
        self.map_arm9(vram);
        let main = Wait { half: 16, word: 18 };
        self.repeat(1, 0x0200_0000, 0x0300_0000, MAIN_SIZE as u32, MAIN, main);
        self.fill_table(1, 0, 0x4000, Some(BIOS7), Wait::NONE, false);
        let work = WORK7_SIZE as u32;
        self.repeat(1, 0x0380_0000, 0x0400_0000, work, WORK7, Wait::NONE);
        self.map_shared();
        self.map_vram(vram);
    }

    /// The ARM9's side: tightly coupled memory lies above all.
    pub fn map_arm9(&mut self, vram: &Vram) {
        self.reads[0][self.window.clone()].fill(0);
        self.writes[0][self.window.clone()].fill(0);
        for address in self.changing(0x0200_0000..0x0300_0000) {
            let page = (address >> 12 & 0xFFF) as usize;
            let wait = if self.map.cached[page >> 6] >> (page & 63) & 1 != 0 {
                Wait::CACHED
            } else {
                Wait { half: 17, word: 19 }
            };
            let place = MAIN + address as usize % MAIN_SIZE;
            self.fill(0, address, 0x1000, Some(place), wait);
        }
        self.map_shared();
        // Palettes and sprites have 2 KiB; the other half of a page is a place of its own.
        for address in self.changing(0x0500_0000..0x0600_0000) {
            self.fill(
                0,
                address,
                0x1000,
                Some(PALETTES),
                Wait { half: 7, word: 9 },
            );
        }
        for address in self.changing(0x0700_0000..0x0800_0000) {
            self.fill(0, address, 0x1000, Some(OAM), Wait { half: 7, word: 7 });
        }
        for address in [0x0500_0000, 0x0700_0000u32] {
            let first = (address >> PAGE_BITS) as usize;
            for entry in &mut self.writes[0][first..first + 0x1000] {
                *entry |= NO_BYTES;
            }
        }
        self.fill_table(0, 0xFFFF_0000, 0x1000, Some(BIOS9), Wait::NONE, false);
        self.map_vram(vram);
        for page in (0..self.map.itcm).step_by(0x1000) {
            let place = ITCM + page as usize % ITCM_SIZE;
            self.fill(0, page, 0x1000, Some(place), Wait::NONE);
        }
        self.map_dtcm();
    }

    /// Only the DTCM has moved: what it lay on comes to light again.
    pub fn move_dtcm(&mut self, base: u32, size: u32, vram: &Vram) {
        let first = (self.map.dtcm_base >> PAGE_BITS) as usize;
        let end = first + (self.map.dtcm >> PAGE_BITS) as usize;
        (self.map.dtcm_base, self.map.dtcm) = (base, size);
        self.window = first..end.min(PAGES);
        self.map_arm9(vram);
        self.window = 0..PAGES;
        self.map_dtcm();
    }

    /// Lies above everything but the ITCM.
    fn map_dtcm(&mut self) {
        let first = u64::from(self.map.itcm);
        let base = u64::from(self.map.dtcm_base);
        let end = (base + u64::from(self.map.dtcm)).min(1 << 32);
        let pages = (base..end).step_by(0x1000);
        for page in pages.filter(|&page| page >= first) {
            let place = DTCM + page as usize % DTCM_SIZE;
            self.fill(0, page as u32, 0x1000, Some(place), Wait::NONE);
        }
    }

    pub fn map_shared(&mut self) {
        let wait = Wait { half: 7, word: 7 };
        let half = SHARED + SHARED_SIZE / 2;
        let ends = [0x0400_0000, 0x0380_0000];
        // Place and size on both sides.
        let sides = match self.map.shared & 3 {
            0 => [Some((SHARED, 0x8000)), None],
            1 => [Some((half, 0x4000)), Some((SHARED, 0x4000))],
            2 => [Some((SHARED, 0x4000)), Some((half, 0x4000))],
            _ => [None, Some((SHARED, 0x8000))],
        };
        for (side, given) in sides.into_iter().enumerate() {
            let wait = if side == 0 { wait } else { Wait::NONE };
            match given {
                Some((place, size)) => {
                    self.repeat(side, 0x0300_0000, ends[side], size, place, wait);
                }
                None if side == 0 => self.fill(0, 0x0300_0000, 0x0100_0000, None, wait),
                None => {
                    let size = WORK7_SIZE as u32;
                    self.repeat(1, 0x0300_0000, ends[1], size, WORK7, wait);
                }
            }
        }
        self.map_dtcm();
    }

    /// Video memory on both sides. Where several banks lie on top of each other there is no
    /// entry; `bus` takes care of that.
    pub fn map_vram(&mut self, vram: &Vram) {
        const BLOCK: u32 = 0x4000;
        for address in (0x0600_0000..0x0700_0000).step_by(BLOCK as usize) {
            for side in 0..2 {
                let banks = vram.banks_at(side, address);
                let place = (banks.count_ones() == 1)
                    .then(|| Vram::place(banks.trailing_zeros() as usize, address));
                let wait = if side == 0 {
                    Wait { half: 7, word: 9 }
                } else {
                    Wait { half: 0, word: 2 }
                };
                self.fill(side, address, BLOCK, place, wait);
            }
            let first = (address >> PAGE_BITS) as usize;
            for entry in &mut self.writes[0][first..first + 4] {
                *entry |= NO_BYTES;
            }
        }
        self.map_dtcm();
    }
}

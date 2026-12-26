//! Decoded instructions of one processor.
//!
//! Opcodes are decoded once and kept in pages of 1 KiB of memory, with two places per opcode
//! and one at the end that leads into the next page. The second place, an odd one, is for
//! what [`Kind::Careful`] in the first one runs: both go through the same jump of the main
//! loop. (With a loop of its own for that, compilers work out all conditions before every
//! instruction.) A write to memory with decoded code
//! puts exactly the written places back to "not decoded". So what a program does, and when
//! the main loop looks at events, never depends on what is decoded already.

use crate::memory::SIZE;
use crate::op::{Kind, Op};

const PAGE: u32 = 0x400;
const PAGE_BITS: u32 = 10;
/// The page for code outside of plain memory.
const ELSEWHERE: usize = SIZE >> PAGE_BITS;
/// Decoded pages are thrown away when there are more than this many places (48 MiB).
const MOST: usize = 4 << 20;

#[derive(Clone, Copy, Default)]
struct Page {
    /// Where the decoded page begins in `ops`, plus one; ARM and Thumb.
    first: [u32; 2],
    /// The address it was decoded for: memory has mirrors.
    owner: u32,
}

pub struct Code {
    pub ops: Vec<Op>,
    pages: Vec<Page>,
    /// Address, first place and opcode size (in bits to shift) of the page being run.
    page: u32,
    first: u32,
    shift: u32,
}

impl Code {
    pub fn new() -> Self {
        Self {
            ops: Vec::new(),
            pages: vec![Page::default(); ELSEWHERE + 1],
            page: u32::MAX,
            first: 0,
            shift: 1,
        }
    }

    pub fn clear(&mut self) {
        self.ops.clear();
        self.pages.fill(Page::default());
        self.page = u32::MAX;
    }

    /// The address of a place in the page being run.
    #[inline(always)]
    pub fn address(&self, at: usize) -> u32 {
        self.page
            .wrapping_add((at as u32).wrapping_sub(self.first) >> 1 << self.shift)
    }

    /// The place of an address, if it is in the page being run.
    #[inline(always)]
    pub fn local(&self, address: u32) -> Option<usize> {
        (address & !(PAGE - 1) == self.page)
            .then(|| (self.first + 2 * ((address & (PAGE - 1)) >> self.shift)) as usize)
    }

    /// The same for a processor that goes on after a pause, maybe in the other kind of code.
    #[inline(always)]
    pub fn resume(&self, address: u32, thumb: bool) -> Option<usize> {
        self.local(address)
            .filter(|_| self.shift == 2 - u32::from(thumb))
    }

    /// From now on another page may be meant, even with the same address.
    pub fn leave_page(&mut self) {
        self.page = u32::MAX;
    }

    /// Other memory may lie outside of plain memory now.
    pub fn forget_all_elsewhere(&mut self) {
        self.wipe(self.pages[ELSEWHERE]);
    }

    pub fn has_left_page(&self) -> bool {
        self.page == u32::MAX
    }

    /// Switches to the page of an address and gives its place. `place` is where the address
    /// lies in plain memory.
    pub fn locate(&mut self, address: u32, place: Option<usize>, thumb: bool) -> usize {
        let page = address & !(PAGE - 1);
        let slot = place.map_or(ELSEWHERE, |place| place >> PAGE_BITS);
        if self.ops.len() > MOST {
            self.clear();
        }
        let kind = usize::from(thumb);
        let shift = 2 - kind as u32;
        let entry = self.pages[slot];
        if entry.first != [0; 2] && entry.owner != page {
            self.wipe(entry);
        }
        self.pages[slot].owner = page;
        let first = if entry.first[kind] != 0 {
            entry.first[kind] - 1
        } else {
            let first = self.ops.len() as u32;
            let end = first as usize + 2 * (PAGE >> shift) as usize;
            self.ops.resize(end, Op::UNDECODED);
            self.ops.resize(end + 2, Op::new(Kind::NextPage, [0; 4], 0));
            self.pages[slot].first[kind] = first + 1;
            first
        };
        (self.page, self.first, self.shift) = (page, first, shift);
        (first + 2 * ((address & (PAGE - 1)) >> shift)) as usize
    }

    /// Decoded instructions know their address, so a page belongs to one mirror at a time.
    fn wipe(&mut self, page: Page) {
        for (kind, first) in page.first.into_iter().enumerate() {
            if first != 0 {
                let start = first as usize - 1;
                self.ops[start..start + 2 * (PAGE as usize >> (2 - kind))].fill(Op::UNDECODED);
            }
        }
    }

    /// Something was written outside of plain memory. There are mirrors, but all of them have the
    /// same places within a page.
    pub fn forget_elsewhere(&mut self, address: u32, size: usize) {
        self.forget(SIZE | (address & (PAGE - 1)) as usize, size);
    }

    /// Something was written to `size` bytes at a place in memory.
    pub fn forget(&mut self, place: usize, size: usize) {
        for (kind, known) in self.pages[place >> PAGE_BITS].first.into_iter().enumerate() {
            if known == 0 {
                continue;
            }
            let shift = 2 - kind as u32;
            let offset = place as u32 & (PAGE - 1);
            let last = (offset + size as u32 - 1).min(PAGE - 1) >> shift;
            for at in offset >> shift..=last {
                self.ops[(known - 1 + 2 * at) as usize] = Op::UNDECODED;
            }
        }
    }
}

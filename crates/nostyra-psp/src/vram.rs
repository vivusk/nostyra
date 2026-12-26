//! Video memory. The machine and the threads that draw share it, page by page: each one has a
//! lock, which is almost always free, because the renderer knows who still needs a page
//! (`renderer.rs`).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub const VRAM: usize = 2 << 20;
pub const VRAM_START: u32 = 0x0400_0000;
/// Bytes and words of a page.
pub const PAGE: usize = 4096;
pub const WORDS: usize = PAGE / 4;
pub const PAGES: usize = VRAM / PAGE;

pub type Words = [u32; WORDS];

/// Where a block of `size` bytes begins in video memory. It repeats four times.
#[inline(always)]
pub const fn in_vram(address: u32, size: usize) -> Option<usize> {
    match place_of(address) {
        Some(place) if size <= VRAM && place <= VRAM - size => Some(place),
        _ => None,
    }
}

/// Where an address is in video memory.
#[inline(always)]
pub const fn place_of(address: u32) -> Option<usize> {
    let place = crate::memory::plain(address);
    if place >> 23 == VRAM_START >> 23 {
        Some(place as usize & (VRAM - 1))
    } else {
        None
    }
}

/// The pages of a block that may go on at the start of video memory.
pub fn pages_around(place: usize, size: usize) -> [std::ops::Range<usize>; 2] {
    let (place, size) = (place % VRAM, size.min(VRAM));
    let first = size.min(VRAM - place);
    [pages_of(place, first), pages_of(0, size - first)]
}

/// The pages that a block touches.
pub fn pages_of(place: usize, size: usize) -> std::ops::Range<usize> {
    let last = (place + size).div_ceil(PAGE).min(PAGES);
    (place / PAGE).min(last)..last
}

/// The pages themselves. Whoever uses them has to know that nobody else is about to.
#[derive(Clone)]
pub struct Pages(Arc<Vec<Mutex<Box<Words>>>>);

impl Pages {
    pub fn new() -> Self {
        let page = || Mutex::new(Box::new([0; WORDS]));
        Self(Arc::new((0..PAGES).map(|_| page()).collect()))
    }

    #[inline(always)]
    pub fn page(&self, page: usize) -> MutexGuard<'_, Box<Words>> {
        self.0[page % PAGES]
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    #[inline]
    pub fn load(&self, place: usize, size: u32) -> u32 {
        let word = self.page(place / PAGE)[place % PAGE / 4];
        match size {
            4 => word,
            2 => word >> (place % 4 / 2 * 16) & 0xFFFF,
            _ => word >> (place % 4 * 8) & 0xFF,
        }
    }

    #[inline]
    pub fn store(&self, place: usize, size: u32, value: u32) {
        let word = &mut self.page(place / PAGE)[place % PAGE / 4];
        let (mask, shift) = match size {
            4 => (u32::MAX, 0),
            2 => (0xFFFF, place % 4 / 2 * 16),
            _ => (0xFF, place % 4 * 8),
        };
        *word = *word & !(mask << shift) | (value & mask) << shift;
    }

    pub fn read(&self, place: usize, into: &mut [u8]) {
        let (mut at, mut into) = (place, into);
        while !into.is_empty() {
            let offset = at % PAGE;
            let size = into.len().min(PAGE - offset);
            let (now, later) = into.split_at_mut(size);
            copy_out(&self.page(at / PAGE), offset, now);
            into = later;
            at += size;
        }
    }

    pub fn write(&self, place: usize, data: &[u8]) {
        let (mut at, mut data) = (place, data);
        while !data.is_empty() {
            let offset = at % PAGE;
            let size = data.len().min(PAGE - offset);
            let (now, later) = data.split_at(size);
            copy_in(&mut self.page(at / PAGE), offset, now);
            data = later;
            at += size;
        }
    }
}

fn copy_out(page: &Words, offset: usize, into: &mut [u8]) {
    if offset.is_multiple_of(4) && into.len().is_multiple_of(4) {
        let words = &page[offset / 4..offset / 4 + into.len() / 4];
        for (bytes, word) in into.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
    } else {
        for (i, byte) in into.iter_mut().enumerate() {
            let at = offset + i;
            *byte = page[at / 4].to_le_bytes()[at % 4];
        }
    }
}

fn copy_in(page: &mut Words, offset: usize, data: &[u8]) {
    if offset.is_multiple_of(4) && data.len().is_multiple_of(4) {
        let words = &mut page[offset / 4..offset / 4 + data.len() / 4];
        for (word, bytes) in words.iter_mut().zip(data.as_chunks::<4>().0) {
            *word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
    } else {
        for (i, byte) in data.iter().enumerate() {
            let at = offset + i;
            let mut bytes = page[at / 4].to_le_bytes();
            bytes[at % 4] = *byte;
            page[at / 4] = u32::from_le_bytes(bytes);
        }
    }
}

/// When pages changed for the last time, on a clock that counts changes.
pub struct Changes {
    at: Vec<u32>,
    time: u32,
    /// Pages of which somebody keeps a copy: only their changes have to be noted.
    is_copied: Vec<bool>,
}

impl Changes {
    pub fn new() -> Self {
        Self {
            at: vec![0; PAGES],
            time: 1,
            is_copied: vec![false; PAGES],
        }
    }

    /// Pages are about to change.
    #[inline]
    pub fn touch(&mut self, pages: std::ops::Range<usize>) {
        for page in pages {
            if std::mem::take(&mut self.is_copied[page]) {
                self.time = self.time.wrapping_add(1);
                self.at[page] = self.time;
            }
        }
    }

    pub fn watch(&mut self, pages: std::ops::Range<usize>) {
        self.is_copied[pages].fill(true);
    }

    pub fn last(&self, pages: std::ops::Range<usize>) -> u32 {
        self.at[pages].iter().copied().max().unwrap_or(0)
    }

    pub fn now(&self) -> u32 {
        self.time
    }

    pub fn forget_everything(&mut self) {
        self.time += 1;
        self.at.fill(self.time);
        self.is_copied.fill(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_go_over_pages() {
        let pages = Pages::new();
        let data: Vec<u8> = (0..9000_u32).map(|i| (i * 7) as u8).collect();
        for place in [0, 4094, 8191, VRAM - 9000] {
            pages.write(place, &data);
            let mut back = vec![0; data.len()];
            pages.read(place, &mut back);
            assert_eq!(back, data);
            assert_eq!(pages.load(place + 5, 1), u32::from(data[5]));
        }
        assert_eq!(in_vram(0x4420_0010, 4), Some(16));
        assert_eq!(in_vram(0x041F_FFFE, 4), None);
        assert_eq!(in_vram(0x0400_0000, VRAM + 1), None);
    }

    #[test]
    fn pages_go_on_at_the_start() {
        assert_eq!(pages_around(VRAM - 1, 2), [PAGES - 1..PAGES, 0..1]);
        assert_eq!(pages_around(VRAM + 5000, 10), [1..2, 0..0]);
        assert_eq!(pages_around(PAGE, 3 * VRAM), [1..PAGES, 0..1]);
    }
}

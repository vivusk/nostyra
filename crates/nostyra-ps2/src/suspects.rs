//! Which pages of main memory hold code that something was made from, and whether they may
//! have been written since. Programs say so themselves, as on the console.

use crate::bus::RAM_BYTES;

pub const PAGE: u32 = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Data,
    /// Something was made from it.
    Code,
    /// And it may have been written since.
    Suspect,
}

pub struct Suspects {
    pages: Vec<Page>,
    any: bool,
}

impl Default for Suspects {
    fn default() -> Self {
        Self {
            pages: vec![Page::Data; RAM_BYTES / PAGE as usize],
            any: false,
        }
    }
}

impl Suspects {
    pub fn is_empty(&self) -> bool {
        !self.any
    }

    pub fn watch(&mut self, page: u32) {
        if let Some(page) = self.pages.get_mut(page as usize) {
            *page = Page::Code;
        }
    }

    pub fn take(&mut self) -> Vec<u32> {
        self.any = false;
        let all: Vec<u32> = (0..self.pages.len() as u32)
            .filter(|page| self.pages[*page as usize] == Page::Suspect)
            .collect();
        for &page in &all {
            self.pages[page as usize] = Page::Code;
        }
        all
    }

    pub fn memory_changed(&mut self, at: u32, bytes: u32) {
        let first = at as usize & (RAM_BYTES - 1);
        let last = (first + bytes.max(1) as usize - 1) / PAGE as usize;
        let end = (last + 1).min(self.pages.len());
        for page in &mut self.pages[(first / PAGE as usize).min(end)..end] {
            if *page == Page::Code {
                *page = Page::Suspect;
                self.any = true;
            }
        }
    }
}

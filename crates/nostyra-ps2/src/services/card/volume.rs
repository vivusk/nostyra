//! What lies on a memory card, below files and folders: clusters of 1024 bytes, the table
//! that chains them, and blocks that are changed so that nothing is lost if the card is
//! pulled out at that moment.
//!
//! From Ross Ridge's description of the file system. What it leaves open (how much of a
//! card may be used, what an empty one looks like) is what cards show that the console's
//! own modules have written in PCEE2.

use crate::side::card::{BLOCK, BYTES, PAGE, PAGES};
use std::collections::BTreeMap;

pub const PAGE_BYTES: usize = 512;
pub const CLUSTER: usize = 1024;
/// Pages in a cluster.
const PAIR: usize = 2;
const CLUSTERS: usize = PAGES / PAIR;
const BLOCKS: usize = PAGES / BLOCK;
const MAGIC: &[u8] = b"Sony PS2 Memory Card Format ";
const VERSION: &[u8] = b"1.2.0.0";

/// An entry of the table: free, the last of a chain, or the next one with this bit.
const FREE: u32 = 0x7FFF_FFFF;
const LAST: u32 = 0xFFFF_FFFF;
const USED: u32 = 0x8000_0000;
/// What an empty file has instead of its first cluster.
pub const NOTHING: u32 = LAST;

/// Where things are on a card of this size.
const LISTS: usize = 8;
const TABLES: usize = 9;
const FIRST: usize = TABLES + CLUSTERS / WORDS;
const WORDS: usize = CLUSTER / 4;
const BACKUPS: [usize; 2] = [BLOCKS - 1, BLOCKS - 2];
const USABLE: usize = BACKUPS[1] * BLOCK / PAIR - FIRST;

/// Results as programs get them (`sceMcRes...`).
pub mod result {
    pub const CHANGED: i32 = -1;
    pub const NO_FORMAT: i32 = -2;
    pub const FULL: i32 = -3;
    pub const NO_ENTRY: i32 = -4;
    pub const DENIED: i32 = -5;
    pub const NOT_EMPTY: i32 = -6;
    pub const TOO_MANY: i32 = -7;
    /// Of the question for the card's kind, and of everything else, without a card.
    pub const NO_CARD: i32 = -11;
    pub const NOT_THERE: i32 = -12;
}
/// Chains that lead nowhere, or a layout that is not known here. Not the number for a card
/// without a format: programs would offer to make one, and what is there would be lost.
const DAMAGED: i32 = result::NOT_THERE;

pub type Outcome<T> = Result<T, i32>;

/// Three bytes for 128, by which one wrong bit can be found.
pub fn checks(data: &[u8]) -> [u8; 3] {
    let odd = |byte: u8| byte.count_ones() as u8 & 1;
    let [mut columns, mut even, mut lines] = [0x77, 0x7F, 0x7F];
    for (i, byte) in data.iter().enumerate() {
        for (bit, mask) in [
            (0, 0x55),
            (1, 0x33),
            (2, 0x0F),
            (4, 0xAA),
            (5, 0xCC),
            (6, 0xF0),
        ] {
            columns ^= odd(byte & mask) << bit;
        }
        if odd(*byte) == 1 {
            even ^= !i as u8 & 0x7F;
            lines ^= i as u8 & 0x7F;
        }
    }
    [columns, even, lines]
}

pub struct Volume<'a> {
    card: &'a mut [u8],
    /// Where the numbers of clusters begin, and how many may be used.
    first: usize,
    usable: usize,
    backups: [usize; 2],
    bad: Vec<usize>,
    /// Pages that are not on the card yet.
    waiting: BTreeMap<usize, [u8; PAGE_BYTES]>,
    /// How many pages take their time. A block counts once, without its backup: then a full
    /// card takes about as long as it does with the console's own modules in PCEE2.
    pub pages: u64,
    /// Something on the card is not as it was.
    pub wrote: bool,
    /// How many blocks can still be written before the card is pulled out.
    #[cfg(test)]
    pub blocks_left: usize,
}

fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

impl<'a> Volume<'a> {
    fn bare(card: &'a mut [u8]) -> Self {
        Self {
            card,
            first: FIRST,
            usable: USABLE,
            backups: BACKUPS,
            bad: Vec::new(),
            waiting: BTreeMap::new(),
            pages: 0,
            wrote: false,
            #[cfg(test)]
            blocks_left: usize::MAX,
        }
    }

    pub fn open(card: &'a mut [u8]) -> Outcome<Self> {
        if card.len() != BYTES {
            return Err(DAMAGED);
        }
        let mut volume = Self::bare(card);
        let head = volume.page(0);
        if !head.starts_with(MAGIC) {
            return Err(result::NO_FORMAT);
        }
        let number = |at| word(&head, at) as usize;
        let (first, end) = (number(0x34), number(0x38));
        let backups = [number(0x40), number(0x44)];
        let known = head[0x28..0x2E] == [0, 2, 2, 0, 16, 0] && number(0x30) == CLUSTERS;
        let fits = first < CLUSTERS && number(0x3C) == 0 && backups[0] != backups[1];
        if !known || !fits || backups.iter().any(|block| !(1..BLOCKS).contains(block)) {
            return Err(DAMAGED);
        }
        // Whole thousands and one for the first folder: that is what both kinds of module
        // give, whether the card says 8135 clusters or 8176.
        let room = backups[0].min(backups[1]) * BLOCK / PAIR;
        volume.usable = (end / 1000 * 1000 + 1).min(room.saturating_sub(first));
        (volume.first, volume.backups) = (first, backups);
        volume.bad = (0..32)
            .map(|i| number(0xD0 + i * 4))
            .filter(|block| *block < BLOCKS)
            .collect();
        volume.finish_what_was_cut_off();
        Ok(volume)
    }

    /// The card was pulled out while a block was changed: its new contents are in the first
    /// backup, its number in the second.
    fn finish_what_was_cut_off(&mut self) {
        let [copy, number] = self.backups;
        let block = word(&self.page(number * BLOCK), 0) as usize;
        if block == LAST as usize {
            return;
        }
        if block < BLOCKS && !self.backups.contains(&block) {
            let from = copy * BLOCK * PAGE;
            self.card
                .copy_within(from..from + BLOCK * PAGE, block * BLOCK * PAGE);
        }
        self.erase(number);
    }

    // ---- pages and blocks ----

    fn page(&self, page: usize) -> [u8; PAGE_BYTES] {
        if let Some(waiting) = self.waiting.get(&page) {
            return *waiting;
        }
        let mut out = [0; PAGE_BYTES];
        let at = page % PAGES * PAGE;
        out.copy_from_slice(&self.card[at..at + PAGE_BYTES]);
        out
    }

    fn erase(&mut self, block: usize) {
        let at = block * BLOCK * PAGE;
        self.card[at..at + BLOCK * PAGE].fill(0xFF);
        self.wrote = true;
    }

    fn program(&mut self, page: usize, data: &[u8; PAGE_BYTES]) {
        let to = &mut self.card[page * PAGE..(page + 1) * PAGE];
        if data.iter().all(|byte| *byte == 0xFF) {
            to.fill(0xFF);
            return;
        }
        to[..PAGE_BYTES].copy_from_slice(data);
        to[PAGE_BYTES..].fill(0);
        for (i, part) in data.as_chunks::<128>().0.iter().enumerate() {
            to[PAGE_BYTES + i * 3..][..3].copy_from_slice(&checks(part));
        }
    }

    /// Puts what waits on the card, block by block. Whatever has to be there before
    /// something else is needs a call of its own.
    pub fn commit(&mut self) {
        while let Some((&page, _)) = self.waiting.first_key_value() {
            let block = page / BLOCK;
            #[cfg(test)]
            {
                if self.blocks_left == 0 {
                    self.waiting.clear();
                    return;
                }
                self.blocks_left -= 1;
            }
            let pages: Vec<_> = (0..BLOCK).map(|i| self.page(block * BLOCK + i)).collect();
            let [copy, number] = self.backups;
            for (i, page) in pages.iter().enumerate() {
                self.program(copy * BLOCK + i, page);
            }
            let mut note = [0xFF; PAGE_BYTES];
            note[..4].copy_from_slice(&(block as u32).to_le_bytes());
            self.program(number * BLOCK, &note);
            #[cfg(test)]
            if self.blocks_left == 0 {
                // Pulled out in the middle of it: the block itself is gone.
                self.erase(block);
                self.waiting.clear();
                return;
            }
            for (i, page) in pages.iter().enumerate() {
                self.program(block * BLOCK + i, page);
            }
            self.erase(number);
            self.pages += BLOCK as u64;
            self.waiting.retain(|page, _| page / BLOCK != block);
        }
    }

    // ---- clusters ----

    fn absolute(&self, cluster: u32) -> Outcome<usize> {
        let place = self.first + cluster as usize % CLUSTERS;
        if cluster as usize >= CLUSTERS || place >= CLUSTERS {
            return Err(DAMAGED);
        }
        Ok(place)
    }

    pub fn cluster(&self, cluster: u32) -> Outcome<Vec<u8>> {
        let page = self.absolute(cluster)? * PAIR;
        Ok([self.page(page), self.page(page + 1)].concat())
    }

    /// `data` is as long as a cluster.
    pub fn set_cluster(&mut self, cluster: u32, data: &[u8]) -> Outcome<()> {
        let page = self.absolute(cluster)? * PAIR;
        for (i, half) in data.as_chunks().0.iter().take(PAIR).enumerate() {
            self.waiting.insert(page + i, *half);
        }
        Ok(())
    }

    /// Where the entry of a cluster is in the table: its page, and the place there.
    fn table_place(&self, cluster: usize) -> Outcome<(usize, usize)> {
        let checked = |place: u32| match place as usize {
            place if place < CLUSTERS => Ok(place),
            _ => Err(DAMAGED),
        };
        let at = |place: usize, i: usize| (place * PAIR + i / 128, i % 128 * 4);
        let head = self.page(0);
        let list = checked(word(&head, 0x50 + cluster / (WORDS * WORDS) * 4))?;
        let (page, i) = at(list, cluster / WORDS % WORDS);
        let table = checked(word(&self.page(page), i))?;
        Ok(at(table, cluster % WORDS))
    }

    fn next(&self, cluster: u32) -> Outcome<u32> {
        self.absolute(cluster)?;
        let (page, at) = self.table_place(cluster as usize)?;
        Ok(word(&self.page(page), at))
    }

    fn set_next(&mut self, cluster: u32, value: u32) -> Outcome<()> {
        self.absolute(cluster)?;
        let (page, at) = self.table_place(cluster as usize)?;
        let mut whole = self.page(page);
        whole[at..at + 4].copy_from_slice(&value.to_le_bytes());
        self.waiting.insert(page, whole);
        Ok(())
    }

    /// All clusters of a file or folder.
    pub fn chain(&self, first: u32) -> Outcome<Vec<u32>> {
        let mut chain = Vec::new();
        let mut cluster = first;
        while cluster != NOTHING {
            if chain.len() == CLUSTERS {
                return Err(DAMAGED);
            }
            chain.push(cluster);
            cluster = match self.next(cluster)? {
                LAST => NOTHING,
                next if next & USED != 0 => next & !USED,
                _ => return Err(DAMAGED),
            };
        }
        Ok(chain)
    }

    /// The first `most` free clusters.
    pub fn free(&self, most: usize) -> Outcome<Vec<u32>> {
        let mut free = Vec::new();
        let mut looked = 0;
        for cluster in 0..CLUSTERS.saturating_sub(self.first) {
            if looked == self.usable || free.len() == most {
                break;
            }
            // A bad block does not count, so that the room stays the same.
            if self
                .bad
                .contains(&((self.first + cluster) / (BLOCK / PAIR)))
            {
                continue;
            }
            looked += 1;
            if self.next(cluster as u32)? & USED == 0 {
                free.push(cluster as u32);
            }
        }
        Ok(free)
    }

    /// Makes a chain of clusters whose contents are on the card already, and hangs it on the
    /// end of another. Until that is done nothing leads to them.
    pub fn link(&mut self, clusters: &[u32], end: Option<u32>) -> Outcome<()> {
        for (i, cluster) in clusters.iter().enumerate() {
            let next = clusters.get(i + 1).map_or(LAST, |next| next | USED);
            self.set_next(*cluster, next)?;
        }
        self.commit();
        if let (Some(end), Some(first)) = (end, clusters.first()) {
            self.set_next(end, first | USED)?;
            self.commit();
        }
        Ok(())
    }

    /// Gives a chain back. One that is damaged stays as it is.
    pub fn release(&mut self, first: u32) -> Outcome<()> {
        for cluster in self.chain(first).unwrap_or_default() {
            self.set_next(cluster, FREE)?;
        }
        self.commit();
        Ok(())
    }

    // ---- the whole card ----

    /// Makes a card empty; `folder` is the first cluster of its first folder. What says that
    /// the card has a format comes last.
    pub fn format(card: &'a mut [u8], folder: &[u8]) -> Self {
        let mut volume = Self::wipe(card);
        let mut head = [0xFF; PAGE_BYTES];
        head[..0x50].fill(0);
        head[..MAGIC.len()].copy_from_slice(MAGIC);
        head[MAGIC.len()..MAGIC.len() + VERSION.len()].copy_from_slice(VERSION);
        let halves = [PAGE_BYTES, PAIR, BLOCK, 0xFF00];
        for (i, value) in halves.into_iter().enumerate() {
            head[0x28 + i * 2..][..2].copy_from_slice(&(value as u16).to_le_bytes());
        }
        head[0x50..0xD0].fill(0);
        head[0x150..0x17C].fill(0);
        let numbers = [
            (0x30, CLUSTERS),
            (0x34, FIRST),
            (0x38, USABLE),
            (0x40, BACKUPS[0]),
            (0x44, BACKUPS[1]),
            (0x50, LISTS),
            // The kind of card and what it can do.
            (0x150, 0x2B02),
            // Sizes that follow from the others: a cluster, its entries, clusters in a
            // block; then nothing, and how many clusters the modules use.
            (0x154, CLUSTER),
            (0x158, WORDS),
            (0x15C, BLOCK / PAIR),
            (0x160, LAST as usize),
            (0x170, USABLE / 1000 * 1000 + 1),
        ];
        for (at, value) in numbers {
            head[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
        }
        let mut all = vec![0xFF; CLUSTER];
        for (i, entry) in all
            .as_chunks_mut()
            .0
            .iter_mut()
            .enumerate()
            .take(FIRST - TABLES)
        {
            *entry = ((TABLES + i) as u32).to_le_bytes();
        }
        volume.put_plain(LISTS, &all);
        for table in 0..FIRST - TABLES {
            for (i, entry) in all.as_chunks_mut().0.iter_mut().enumerate() {
                let cluster = table * WORDS + i;
                let is_free = (1..USABLE).contains(&cluster);
                *entry = if is_free { FREE } else { LAST }.to_le_bytes();
            }
            volume.put_plain(TABLES + table, &all);
        }
        volume.put_plain(FIRST, folder);
        volume.program(0, &head);
        volume.usable = USABLE / 1000 * 1000 + 1;
        volume.pages += (FIRST * PAIR) as u64;
        volume
    }

    /// Takes a card's format away, and all that was on it.
    pub fn wipe(card: &'a mut [u8]) -> Self {
        let mut volume = Self::bare(card);
        volume.card.fill(0xFF);
        volume.pages = BLOCKS as u64;
        volume
    }

    /// For a card that has just been erased.
    fn put_plain(&mut self, cluster: usize, data: &[u8]) {
        for (i, half) in data.as_chunks().0.iter().take(PAIR).enumerate() {
            self.program(cluster * PAIR + i, half);
        }
    }
}

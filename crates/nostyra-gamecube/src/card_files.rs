//! Saves of other programs onto a new card. Dolphin keeps each save in a `.gci` file: its
//! entry in the card's list, and then its blocks.

use std::path::Path;

use crate::card::{put, seal, Card, SECTOR};

const ENTRY: usize = 0x40;
const ENTRIES: usize = 127;
/// Where an entry says which block is its first, and how many it has.
const FIRST_BLOCK: usize = 0x36;
const BLOCKS: usize = 0x38;
/// Both copies of the list, and of the table that leads from block to block.
const LISTS: [usize; 2] = [0x2000, 0x4000];
const TABLES: [usize; 2] = [0x6000, 0x8000];
/// The blocks before belong to the card itself.
const OWN: usize = 5;
const LAST_ONE: u16 = 0xFFFF;

impl Card {
    /// Puts a save on the card. False if it is none, or if there is no room or already one
    /// of this name.
    pub fn add_save(&mut self, file: &[u8]) -> bool {
        let Some((entry, blocks)) = file.split_at_checked(ENTRY) else {
            return false;
        };
        let word = |bytes: &[u8], at: usize| u16::from_be_bytes([bytes[at], bytes[at + 1]]);
        let count = usize::from(word(entry, BLOCKS));
        let card = self.data_mut();
        let name = |entry: &[u8]| (entry[..6].to_vec(), entry[8..0x28].to_vec());
        let list = &card[LISTS[0]..][..ENTRY * ENTRIES];
        let mut entries = list.as_chunks::<ENTRY>().0.iter();
        let Some(place) = entries.clone().position(|entry| entry[0] == 0xFF) else {
            return false;
        };
        let known = entries.any(|old| name(old) == name(entry));
        let table = &card[TABLES[0]..][..SECTOR];
        let free: Vec<usize> = (OWN..(card.len() / SECTOR).min(SECTOR / 2))
            .filter(|&block| word(table, block * 2) == 0)
            .take(count)
            .collect();
        let is_save = entry[0] != 0xFF && count != 0 && blocks.len() == count * SECTOR;
        if known || !is_save || free.len() < count {
            return false;
        }
        for (&block, data) in free.iter().zip(blocks.as_chunks::<SECTOR>().0) {
            card[block * SECTOR..][..SECTOR].copy_from_slice(data);
        }
        for at in LISTS {
            let list = &mut card[at..][..SECTOR];
            let new = &mut list[place * ENTRY..][..ENTRY];
            new.copy_from_slice(entry);
            put(new, FIRST_BLOCK, free[0] as u16);
            seal(list, 0..0x1FFC, 0x1FFC);
        }
        for at in TABLES {
            let table = &mut card[at..][..SECTOR];
            for (i, &block) in free.iter().enumerate() {
                let next = free.get(i + 1).map_or(LAST_ONE, |&next| next as u16);
                put(table, block * 2, next);
            }
            let left = word(table, 6) - count as u16;
            put(table, 6, left);
            put(table, 8, free[count - 1] as u16);
            seal(table, 4..SECTOR, 0);
        }
        true
    }

    /// Takes all saves that Dolphin has in a game's folder.
    pub fn add_saves_of_dolphin(&mut self, folder: &Path) -> usize {
        let regions = ["USA", "EUR", "JAP"].iter();
        let folders = regions.map(|region| folder.join("User/GC").join(region).join("Card A"));
        let mut files: Vec<_> = folders
            .filter_map(|folder| std::fs::read_dir(folder).ok())
            .flatten()
            .filter_map(|file| Some(file.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|e| e == "gci"))
            .collect();
        files.sort();
        files
            .iter()
            .filter(|path| std::fs::read(path).is_ok_and(|file| self.add_save(&file)))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn save(name: &[u8], blocks: u16) -> Vec<u8> {
        let mut file = vec![0; ENTRY + usize::from(blocks) * SECTOR];
        file[..name.len()].copy_from_slice(name);
        put(&mut file, BLOCKS, blocks);
        file[ENTRY..].fill(name[0]);
        file
    }

    #[test]
    fn saves_follow_each_other() {
        let mut card = Card::formatted(0, false);
        assert!(card.add_save(&save(b"GAME01", 2)) && card.add_save(&save(b"MORE01", 3)));
        // Once more, damaged, and too large.
        assert!(!card.add_save(&save(b"GAME01", 1)));
        assert!(!card.add_save(&save(b"CUT_01", 2)[..SECTOR]));
        assert!(!card.add_save(&save(b"HUGE01", 247)));
        let data = card.data();
        assert_eq!(data[LISTS[1] + ENTRY + FIRST_BLOCK..][..4], [0, 7, 0, 3]);
        let chain = [0, 6, 0xFF, 0xFF, 0, 8, 0, 9, 0xFF, 0xFF, 0, 0];
        assert_eq!(data[TABLES[1] + 10..][..12], chain);
        assert_eq!(data[TABLES[1] + 6..][..4], [0, 246, 0, 9]);
        assert_eq!(data[7 * SECTOR], b'M');
    }
}

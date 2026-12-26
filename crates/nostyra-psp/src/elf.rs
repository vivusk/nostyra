//! Programs: an ELF file, either for a fixed address or with a list of what has to change
//! when it goes somewhere else, and what it imports.

use crate::console::Console;
use crate::memory::RAM;
use crate::system::blocks::USER;
use crate::system::IMPORTS;

const ENCRYPTED: &str = "This game's program is encrypted, and the disc has no other copy of it. \
                         Nostyra has no keys to read it.";

/// Kinds of segments and sections with places to change.
const RELOCATIONS: u32 = 0x7000_00A0;
const PACKED_RELOCATIONS: u32 = 0x7000_00A1;
/// A file that may go anywhere.
const RELOCATABLE: u32 = 0xFFA0;

/// Reads numbers from a file. Behind its end, everything is 0.
struct File<'a>(&'a [u8]);

impl File<'_> {
    fn word(&self, at: usize) -> u32 {
        let bytes = self.0.get(at..at.saturating_add(4));
        bytes.map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn short(&self, at: usize) -> u32 {
        self.word(at) & 0xFFFF
    }
    fn piece(&self, at: usize, size: usize) -> &[u8] {
        let end = at.saturating_add(size).min(self.0.len());
        self.0.get(at..end).unwrap_or(&[])
    }
}

pub fn is_program(data: &[u8]) -> bool {
    data.starts_with(b"\x7FELF")
}

pub fn is_encrypted(data: &[u8]) -> bool {
    data.starts_with(b"~PSP")
}

pub fn encrypted() -> String {
    ENCRYPTED.to_owned()
}

/// What the system needs to start the program.
pub struct Program {
    pub entry: u32,
    pub gp: u32,
    pub name: [u8; 32],
    /// Where its first segment is, and how large that is.
    pub place: [u32; 2],
}

struct Segment {
    offset: usize,
    address: u32,
    file_size: usize,
    size: u32,
}

impl Console {
    /// Puts a program into memory.
    pub fn load_program(&mut self, data: &[u8]) -> Result<Program, String> {
        let file = File(data);
        if !is_program(data) || file.short(18) != 8 {
            return Err("This is not a program for the PSP.".to_owned());
        }
        let heads = file.word(28) as usize;
        let (head_size, count) = (file.short(42) as usize, file.short(44) as usize);
        let head = |i: usize| heads.saturating_add(i * head_size.max(32));
        let kinds = |i: usize| file.word(head(i));
        let segments: Vec<Segment> = (0..count)
            .filter(|&i| kinds(i) == 1)
            .map(|i| Segment {
                offset: file.word(head(i) + 4) as usize,
                address: file.word(head(i) + 8),
                file_size: file.word(head(i) + 16) as usize,
                size: file.word(head(i) + 20),
            })
            .collect();
        // Each piece of memory belongs to one of them.
        let too_large = || "The program does not fit into memory.".to_owned();
        let sum = segments.iter().map(|segment| u64::from(segment.size));
        if sum.sum::<u64>() > RAM as u64 {
            return Err(too_large());
        }
        let is_movable = file.short(16) == RELOCATABLE;
        let end = |segment: &Segment| segment.address.saturating_add(segment.size);
        let last = segments.iter().map(end).max().unwrap_or(0);
        let base = if is_movable {
            let start = self.allocate_at(USER.start + 0x4000, last);
            start.ok_or_else(too_large)?
        } else {
            let first = segments.iter().map(|s| s.address).min().unwrap_or(0) & !255;
            let size = last.checked_sub(first).ok_or_else(too_large)?;
            self.allocate_at(first, size).ok_or_else(too_large)?;
            0
        };
        for segment in &segments {
            let to = base.wrapping_add(segment.address);
            self.fill(to, segment.size, 0);
            let size = segment.file_size.min(segment.size as usize);
            self.write_bytes(to, file.piece(segment.offset, size));
        }
        if is_movable {
            if (0..count).any(|i| kinds(i) == PACKED_RELOCATIONS) {
                return Err("This program is packed in a way that is not known yet.".into());
            }
            let piece = |at: usize| [file.word(at) as usize, file.word(at + 4) as usize];
            let sections = file.word(32) as usize;
            let section_size = file.short(46).max(40) as usize;
            let mut lists: Vec<[usize; 2]> = (0..file.short(48) as usize)
                .map(|i| sections.saturating_add(i * section_size))
                .filter(|&at| file.word(at.saturating_add(4)) == RELOCATIONS)
                .map(|at| piece(at.saturating_add(16)))
                .collect();
            if lists.is_empty() {
                // Without sections, the segments have them. Where there are both, they are the
                // same lists.
                let lists_of_segments = (0..count).filter(|&i| kinds(i) == RELOCATIONS);
                lists.extend(lists_of_segments.map(|i| {
                    let [at, size] = [4, 16].map(|field| file.word(head(i) + field) as usize);
                    [at, size]
                }));
            }
            // Each place changes once, however often its list is named.
            lists.sort_unstable();
            lists.dedup();
            let sum = lists.iter().map(|[_, size]| *size as u64);
            if sum.sum::<u64>() > data.len() as u64 {
                return Err("The program is damaged.".to_owned());
            }
            for [at, size] in lists {
                self.relocate(file.piece(at, size), &segments, base);
            }
        }
        // The first segment says where the module's description is in the file.
        let first = (0..count).find(|&i| kinds(i) == 1).unwrap_or(0);
        let info = file.word(head(first) + 12) & 0x7FFF_FFFF;
        let info = segments
            .iter()
            .find(|s| {
                let offset = s.offset as u32;
                (offset..offset.saturating_add(s.file_size as u32)).contains(&info)
            })
            .map(|s| {
                let inside = info.wrapping_sub(s.offset as u32);
                base.wrapping_add(s.address).wrapping_add(inside)
            })
            .ok_or("The program does not describe itself.")?;
        let mut name = [0; 32];
        name[..28].copy_from_slice(&self.read_bytes(info.wrapping_add(4), 28));
        let gp = self.read_word(info.wrapping_add(32));
        let list = [44, 48].map(|at| self.read_word(info.wrapping_add(at)));
        self.link(list[0].max(USER.start), list[1].min(USER.end));
        Ok(Program {
            entry: base.wrapping_add(file.word(24)),
            gp,
            name,
            place: segments
                .first()
                .map_or([0; 2], |s| [base.wrapping_add(s.address), s.size]),
        })
    }

    /// Changes all places in the program that depend on where it is.
    fn relocate(&mut self, list: &[u8], segments: &[Segment], base: u32) {
        let list = File(list);
        let count = list.0.len() / 8;
        let place = |i: usize| {
            let info = list.word(i * 8 + 4);
            let segment = |number: u32| segments.get(number as usize).map_or(0, |s| s.address);
            let at = base.wrapping_add(segment(info >> 8 & 0xFF));
            let more = base.wrapping_add(segment(info >> 16 & 0xFF));
            (info & 0xFF, at.wrapping_add(list.word(i * 8)), more)
        };
        // For each upper half, where the next lower half is.
        let mut low = None;
        let mut lows = vec![None; count];
        for i in (0..count).rev() {
            lows[i] = low;
            let (kind, at, _) = place(i);
            if kind == 6 {
                low = Some(at);
            }
        }
        for (i, low) in lows.into_iter().enumerate() {
            let (kind, at, more) = place(i);
            let word = self.read_word(at);
            let new = match kind {
                2 => word.wrapping_add(more),
                4 => word & 0xFC00_0000 | (word & 0x3FF_FFFF).wrapping_add(more >> 2) & 0x3FF_FFFF,
                5 => {
                    // The lower half is in one of the next places, and has a sign.
                    let low = low.map_or(0, |at| self.read_word(at) as i16 as u32);
                    let whole = (word << 16).wrapping_add(low).wrapping_add(more);
                    word & 0xFFFF_0000 | whole.wrapping_add(0x8000) >> 16
                }
                6 => word & 0xFFFF_0000 | word.wrapping_add(more) & 0xFFFF,
                _ => continue,
            };
            self.write_word(at, new);
        }
    }

    /// The number of a library, by its name. The last one is for all that are too many.
    fn library(&mut self, name: u32) -> u8 {
        let name = self.name(name);
        let libraries = &mut self.kernel.libraries;
        let place = libraries
            .iter()
            .position(|known| *known == name || known[0] == 0)
            .unwrap_or(libraries.len() - 1);
        libraries[place] = name;
        place as u8
    }

    /// Turns imported functions into calls of the system.
    fn link(&mut self, from: u32, to: u32) {
        let mut at = from;
        while at.saturating_add(20) <= to {
            let sizes = self.read_word(at + 8);
            let (hashes, places) = (self.read_word(at + 12), self.read_word(at + 16));
            let library = self.library(self.read_word(at));
            for i in 0..sizes >> 16 {
                let number = self.kernel.import_count;
                if number as usize >= IMPORTS {
                    return;
                }
                self.kernel.import_count += 1;
                self.kernel.imports[number as usize] = self.read_word(hashes.wrapping_add(4 * i));
                self.kernel.import_libraries[number as usize] = library;
                let place = places.wrapping_add(8 * i);
                self.write_word(place, 0x03E0_0008);
                self.write_word(place.wrapping_add(4), number << 6 | 0xC);
            }
            at += (sizes & 0xFF).max(5) * 4;
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn put(data: &mut [u8], at: usize, words: &[u32]) {
        for (i, word) in words.iter().enumerate() {
            data[at + 4 * i..][..4].copy_from_slice(&word.to_le_bytes());
        }
    }

    /// A program for any address. Its only code is at 0x100, and a list of `count` places to
    /// change is at 0x200: named by the program's head, by a section, or by both.
    fn movable(count: usize, by_head: bool, by_section: bool) -> Vec<u8> {
        let mut data = vec![0; 0x400 + 8 * count];
        data[..4].copy_from_slice(b"\x7FELF");
        put(&mut data, 16, &[8 << 16 | RELOCATABLE, 1, 0, 0x34, 0x3A0]);
        // Two heads with 32 bytes each, and one section with 40.
        for (i, word) in [32_u16, 2, 40, 1, 0].into_iter().enumerate() {
            data[42 + 2 * i..][..2].copy_from_slice(&word.to_le_bytes());
        }
        let size = (8 * count) as u32;
        put(&mut data, 0x34, &[1, 0x100, 0, 0x140, 0x80, 0x100, 7, 16]);
        if by_head {
            put(&mut data, 0x54, &[RELOCATIONS, 0x400, 0, 0, size, 0, 0, 0]);
        }
        if by_section {
            put(&mut data, 0x3A0, &[0, RELOCATIONS, 0, 0, 0x400, size]);
        }
        // lui r2, 1; addiu r2, r2, 0x8004; a word.
        put(&mut data, 0x100, &[0x3C02_0001, 0x2442_8004, 0x10]);
        for i in 0..count {
            let entry = [[0, 5], [4, 6], [8, 2]]
                .get(i)
                .copied()
                .unwrap_or([0x20, 5]);
            put(&mut data, 0x400 + 8 * i, &entry);
        }
        data
    }

    #[test]
    fn nobody_waits_for_a_program_that_is_made_up() {
        let start = std::time::Instant::now();
        // As many segments as there can be, each as large as memory.
        let mut data = vec![0; 0x34 + 32 * 0xFFFF];
        data[..4].copy_from_slice(b"\x7FELF");
        put(&mut data, 16, &[8 << 16 | RELOCATABLE, 1, 0, 0x34]);
        for (at, value) in [(42, 32_u16), (44, 0xFFFF)] {
            data[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
        for i in 0..0xFFFF {
            put(
                &mut data,
                0x34 + 32 * i,
                &[1, 0, 0, 0, 0, 0x100_0000, 7, 16],
            );
        }
        assert!(Console::with_program(data.clone()).is_err());
        // One segment, and the same places to change again and again.
        put(&mut data, 0x34, &[1, 0x34, 0, 0x34, 0x80, 0x100, 7, 16]);
        for i in 1..0xFFFF {
            let head = [RELOCATIONS, 8 * i as u32, 0, 0, 0x10_0000, 0, 0, 0];
            put(&mut data, 0x34 + 32 * i, &head);
        }
        assert!(Console::with_program(data).is_err());
        assert!(start.elapsed().as_secs() < 5);
    }

    fn words(data: Vec<u8>) -> [u32; 4] {
        let console = Console::with_program(data).expect("it is a program");
        let base = USER.start + 0x4000;
        [0, 4, 8, 0x20].map(|at| console.read_word(base + at))
    }

    #[test]
    fn places_change_once_however_often_they_are_named() {
        // The base is 0x0880_4000: 0x8004 with its sign gives 0x0880_C004 in all.
        let expected = [0x3C02_0881, 0x2442_C004, 0x0880_4010, 0];
        for (by_head, by_section) in [(true, false), (false, true), (true, true)] {
            assert_eq!(words(movable(3, by_head, by_section)), expected);
        }
    }

    #[test]
    fn a_long_list_without_lower_halves_takes_no_time() {
        let start = std::time::Instant::now();
        words(movable(1 << 18, false, true));
        assert!(start.elapsed().as_secs() < 5);
    }
}

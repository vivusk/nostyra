//! Programs: an ELF file, either for a fixed address or with a list of what has to change
//! when it goes somewhere else, and what it imports.

use crate::console::Console;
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
        let head = |i: usize| heads + i * head_size.max(32);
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
        let is_movable = file.short(16) == RELOCATABLE;
        let end = |segment: &Segment| segment.address.saturating_add(segment.size);
        let last = segments.iter().map(end).max().unwrap_or(0);
        let too_large = || "The program does not fit into memory.".to_owned();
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
            for i in 0..count {
                let (at, size) = (file.word(head(i) + 4) as usize, file.word(head(i) + 16));
                match kinds(i) {
                    RELOCATIONS => self.relocate(file.piece(at, size as usize), &segments, base),
                    PACKED_RELOCATIONS => {
                        return Err("This program is packed in a way that is not known yet.".into());
                    }
                    _ => {}
                }
            }
            let sections = file.word(32) as usize;
            let section_size = file.short(46).max(40) as usize;
            for i in 0..file.short(48) as usize {
                let section = sections + i * section_size;
                if file.word(section + 4) == RELOCATIONS {
                    let (at, size) = (file.word(section + 16), file.word(section + 20));
                    self.relocate(file.piece(at as usize, size as usize), &segments, base);
                }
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
            .map(|s| base + s.address + (info - s.offset as u32))
            .ok_or("The program does not describe itself.")?;
        let mut name = [0; 32];
        name[..28].copy_from_slice(&self.read_bytes(info + 4, 28));
        let gp = self.read_word(info + 32);
        self.link(self.read_word(info + 44), self.read_word(info + 48));
        Ok(Program {
            entry: base.wrapping_add(file.word(24)),
            gp,
            name,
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
        for i in 0..count {
            let (kind, at, more) = place(i);
            let word = self.read_word(at);
            let new = match kind {
                2 => word.wrapping_add(more),
                4 => word & 0xFC00_0000 | (word & 0x3FF_FFFF).wrapping_add(more >> 2) & 0x3FF_FFFF,
                5 => {
                    // The lower half is in one of the next places, and has a sign.
                    let low = (i + 1..count.min(i + 4096)).map(place).find(|p| p.0 == 6);
                    let low = low.map_or(0, |(_, at, _)| self.read_word(at) as i16 as u32);
                    let whole = (word << 16).wrapping_add(low).wrapping_add(more);
                    word & 0xFFFF_0000 | whole.wrapping_add(0x8000) >> 16
                }
                6 => word & 0xFFFF_0000 | word.wrapping_add(more) & 0xFFFF,
                _ => continue,
            };
            self.write_word(at, new);
        }
    }

    /// Turns imported functions into calls of the system.
    fn link(&mut self, from: u32, to: u32) {
        let mut at = from;
        while at + 20 <= to {
            let sizes = self.read_word(at + 8);
            let (hashes, places) = (self.read_word(at + 12), self.read_word(at + 16));
            for i in 0..sizes >> 16 {
                let number = self.kernel.import_count;
                if number as usize >= IMPORTS {
                    return;
                }
                self.kernel.import_count += 1;
                self.kernel.imports[number as usize] = self.read_word(hashes + 4 * i);
                let place = places + 8 * i;
                self.write_word(place, 0x03E0_0008);
                self.write_word(place + 4, number << 6 | 0xC);
            }
            at += (sizes & 0xFF).max(5) * 4;
        }
    }
}

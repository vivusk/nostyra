//! The services of the other computer, by their numbers.

mod card;
pub(crate) mod drive;
pub(crate) mod pad;

use crate::console::Console;
use crate::disc::SECTOR;

/// What a call gives: its result, data for other places, and cycles that it takes.
type Answer = (Vec<u8>, Vec<(u32, Vec<u8>)>, u64);

/// Cycles to read a sector from the disc, at the drive's usual speed.
const SECTOR_TIME: u64 = 150_000;

fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

const FAILED: u32 = u32::MAX;

impl Console {
    /// A field is over: whatever the other computer does each time.
    pub fn side_field(&mut self) {
        self.show_pads();
    }

    fn side_text(&self, at: u32) -> String {
        let from = at as usize & (self.side.memory.len() - 1);
        let bytes = &self.side.memory[from..];
        let end = bytes.iter().take(1024).position(|b| *b == 0).unwrap_or(0);
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    }

    pub(crate) fn serve_call(
        &mut self,
        service: u32,
        function: u32,
        at: u32,
        size: u32,
        room: u32,
    ) -> Answer {
        match service {
            0x8000_0001 => self.serve_files(function, at),
            0x8000_0003 => self.serve_heap(function, at),
            0x8000_0006 => self.serve_modules(function, at),
            0x8000_0100 | 0x8000_0101 => self.serve_pads(true, at),
            0x8000_010F | 0x8000_011F => self.serve_pads(false, at),
            0x8000_0400 => self.serve_cards(function, at),
            0x8000_0592 => self.serve_drive_start(),
            0x8000_0593 => self.serve_drive_questions(function, at),
            0x8000_0595 => self.serve_drive(function, at),
            0x8000_0597 => self.serve_search(at, size),
            0x8000_059A => self.serve_drive_ready(),
            _ => {
                let first: Vec<_> = (0..4).map(|i| self.side.word(at + i * 4)).collect();
                self.note(|| {
                    format!(
                        "{service:08X} function {function:X}, {size} in, {room} out, {first:X?}"
                    )
                });
                (Vec::new(), Vec::new(), 0)
            }
        }
    }

    fn serve_heap(&mut self, function: u32, at: u32) -> Answer {
        let first = self.side.word(at);
        let result = match function {
            1 => {
                let place = self.side.heap;
                self.side.heap = place.saturating_add(first.min(1 << 24).next_multiple_of(256));
                place
            }
            _ => 0,
        };
        (words(&[result]), Vec::new(), 0)
    }

    fn serve_modules(&mut self, function: u32, at: u32) -> Answer {
        let result = match function {
            0xFF => return (self.side.version.to_vec(), Vec::new(), 0),
            0 | 6 => {
                let name = self.side_text(at + 8);
                self.note(|| format!("module {name}"));
                self.side.modules += 1;
                vec![self.side.modules + 30, 0]
            }
            1 => {
                let name = self.side_text(at + 8);
                self.note(|| format!("loads program {name}"));
                let data = self.side.disc.as_mut().and_then(|disc| {
                    let file = disc.find(&name)?;
                    Some(disc.read(file))
                });
                let entry = data.and_then(|data| self.load_program_file(&data).ok());
                vec![entry.unwrap_or(0), 0]
            }
            _ => vec![0, 0],
        };
        (words(&result), Vec::new(), 0)
    }

    fn serve_files(&mut self, function: u32, at: u32) -> Answer {
        let word = |i: u32| self.side.word(at + i * 4);
        let (first, second, third, fourth) = (word(0), word(1), word(2), word(3));
        let mut more = Vec::new();
        let mut time = 0;
        let result = match function {
            0 => {
                let name = self.side_text(at + 4);
                let disc = self.side.disc.as_ref();
                match disc.and_then(|disc| disc.find(&name)) {
                    Some(file) => {
                        let free = (3..).find(|id| !self.side.open_files.contains_key(id));
                        let id = free.unwrap_or(3);
                        self.side.open_files.insert(id, (file, 0));
                        id
                    }
                    None => {
                        self.note(|| format!("no file {name}"));
                        FAILED
                    }
                }
            }
            1 => {
                self.side.open_files.remove(&first);
                0
            }
            2 => {
                let data = self.read_open_file(first, third);
                time = data.len().div_ceil(SECTOR) as u64 * SECTOR_TIME;
                let count = data.len() as u32;
                // Whole parts go straight to their place, so nothing is left for the
                // main processor to copy.
                more.push((second, data));
                if fourth != 0 {
                    more.push((fourth, vec![0; 16]));
                }
                count
            }
            4 => match self.side.open_files.get_mut(&first) {
                Some((file, place)) => {
                    let from = match third {
                        1 => *place,
                        2 => file.size,
                        _ => 0,
                    };
                    *place = from.wrapping_add(second);
                    *place
                }
                None => FAILED,
            },
            _ => {
                self.note(|| format!("file function {function} {first:X} {second:X}"));
                0
            }
        };
        (words(&[result]), more, time)
    }

    fn read_open_file(&mut self, id: u32, bytes: u32) -> Vec<u8> {
        let side = &mut self.side;
        let (Some((file, place)), Some(disc)) = (side.open_files.get_mut(&id), &mut side.disc)
        else {
            return Vec::new();
        };
        let count = bytes
            .min(file.size.saturating_sub(*place))
            .min(crate::bus::RAM_BYTES as u32) as usize;
        let mut data = Vec::with_capacity(count + SECTOR * 2);
        let skipped = *place as usize % SECTOR;
        let mut sector = file.sector + *place / SECTOR as u32;
        while data.len() < skipped + count {
            data.extend_from_slice(&disc.sector(sector));
            sector = sector.wrapping_add(1);
        }
        *place += count as u32;
        data.drain(..skipped);
        data.truncate(count);
        data
    }
}

//! The services of the other computer, by their numbers.

pub(crate) mod card;
pub(crate) mod drive;
mod files;
pub(crate) mod pad;

use crate::console::Console;

/// What a call gives: its result, data for other places, and cycles that it takes.
type Answer = (Vec<u8>, Vec<(u32, Vec<u8>)>, u64);

/// Cycles to read a sector from the disc. Not measured: the own choice of 4 MB a second,
/// three times the speed of a film, where the drive may reach four times.
const SECTOR_TIME: u64 = 150_000;

fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

impl Console {
    /// A field is over: whatever the other computer does each time.
    pub fn side_field(&mut self, kind: u32) {
        self.side_field_turn(kind);
        if kind == 1 {
            return;
        }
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
            1 => self.side.allocate(0, first, 0),
            2 => self.side.free(first),
            _ => 0,
        };
        (words(&[result]), Vec::new(), 0)
    }

    fn serve_modules(&mut self, function: u32, at: u32) -> Answer {
        let first = self.side.word(at);
        let result = match function {
            0xFF => return (self.side.version.to_vec(), Vec::new(), 0),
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
            8 => vec![self.side.unload(first), 0],
            9 => {
                let name = self.side_text(at + 8);
                vec![self.side.module_named(&name).unwrap_or(u32::MAX), 0]
            }
            _ => {
                self.note(|| format!("module question {function}"));
                vec![0, 0]
            }
        };
        (words(&result), Vec::new(), 0)
    }
}

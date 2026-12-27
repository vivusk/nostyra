//! Files, as the main program opens them. Two protocols are in use. In the older one the
//! answer of a call is the result. In the newer one, which begins with a call that tells of
//! a buffer, the answer only says that the call has arrived; the result comes later, in the
//! buffer, with a command that wakes the thread that waits for it. How the newer one looks
//! was read out of a game's own code.

use super::{words, Answer, SECTOR_TIME};
use crate::console::Console;
use crate::disc::SECTOR;
use crate::side::link::packet;

const FAILED: u32 = u32::MAX;
/// `ENODEV`
const NO_DEVICE: u32 = 0u32.wrapping_sub(19);

mod function {
    pub const OPEN: u32 = 0;
    pub const CLOSE: u32 = 1;
    pub const READ: u32 = 2;
    pub const WRITE: u32 = 3;
    pub const SEEK: u32 = 4;
    /// Those that take the name of something, not the number of an open file: remove, make
    /// and remove a folder, open a folder, get and set what is known of a file, format,
    /// rename, change the folder, sync, mount, unmount, device commands, links.
    pub const NAMED: [u32; 15] = [6, 7, 8, 9, 12, 13, 14, 17, 18, 19, 20, 21, 23, 24, 25];
    pub const START: u32 = 255;
}

/// The command that brings a result, and how much of the buffer belongs to it.
const RESULT: u32 = 0x8000_0011;
const RESULT_BYTES: usize = 164;
/// Cycles between the answer of a call and the result. Not measured: the own choice of a
/// quarter of a millisecond, long enough for a program to wait for it.
const LATER: u64 = 80_000;

/// A result, data for other places, and cycles that it takes.
type Outcome = (u32, Vec<(u32, Vec<u8>)>, u64);

impl Console {
    pub(super) fn serve_files(&mut self, function: u32, at: u32) -> Answer {
        let word = |i: u32| self.side.word(at + i * 4);
        if function == function::START {
            self.side.file_results = word(0) & 0x1FFF_FFFF;
            return (words(&[0]), Vec::new(), 0);
        }
        if self.side.file_results == 0 {
            let more = word(3);
            let name = if function == function::OPEN { 4 } else { 0 };
            let (result, mut data, time) = self.file_function(function, at, at + name);
            if function == function::READ && more != 0 {
                // Whole parts go straight to their place, so nothing is left for the main
                // processor to copy.
                data.push((more, vec![0; 16]));
            }
            return (words(&[result]), data, time);
        }
        // Who waits, where the result goes and how long it is, then what the call is about.
        let [who, to, size] = [word(0), word(1), word(2)];
        let name = if function == function::OPEN { 20 } else { 12 };
        let (result, mut data, time) = self.file_function(function, at + 12, at + name);
        let mut answer = words(&[who, function, to, size.min(4), result]);
        answer.resize(RESULT_BYTES, 0);
        data.push((self.side.file_results, answer));
        self.answer_main(data, packet(RESULT, 0, &[]), LATER + time);
        (words(&[1]), Vec::new(), 0)
    }

    /// `at` is where the arguments are, `name` where the name is, if there is one.
    fn file_function(&mut self, function: u32, at: u32, name: u32) -> Outcome {
        let [first, second, third] = [0, 4, 8].map(|i| self.side.word(at + i));
        let mut data = Vec::new();
        let mut time = 0;
        let result = match function {
            function::OPEN => {
                let name = self.side_text(name);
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
            function::CLOSE => {
                self.side.open_files.remove(&first);
                0
            }
            function::READ => {
                let read = self.side.read_open_file(first, third);
                time = read.len().div_ceil(SECTOR) as u64 * SECTOR_TIME;
                let count = read.len() as u32;
                data.push((second, read));
                count
            }
            // What a program writes for its makers to read.
            function::WRITE if first == 1 || first == 2 => third,
            function::SEEK => self.side.seek_open_file(first, second, third),
            // There is nothing but the disc: no hard disk, for one, which games ask about.
            _ if function::NAMED.contains(&function) => {
                let name = self.side_text(name);
                self.note(|| format!("file function {function} for {name}: no such device"));
                NO_DEVICE
            }
            _ => {
                self.note(|| format!("file function {function} {first:X} {second:X} fails"));
                FAILED
            }
        };
        (result, data, time)
    }
}

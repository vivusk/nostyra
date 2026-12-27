//! Files and devices of IOS, as a program opens and asks them.

use super::di::Drive;
use super::es::data_folder;
use super::ipc::{ORDER_BYTES, TO_ANSWER};
use super::nand::{is_within, Nand, WRITES};
use super::partition::Partition;
use super::radio::Radio;
use crate::console::Console;

/// Mistakes as IOS numbers them.
pub mod error {
    pub const INVALID: i32 = -4;
    pub const NOT_THERE: i32 = -6;
    pub const TOO_MANY: i32 = -5;
    /// There are more orders than IOS has room for.
    pub const NO_ROOM: i32 = -8;
}

/// How many files and devices may be open at once.
const MOST_FILES: usize = 32;
/// Orders that wait for the same thing, or for their turn. Programs have one or two.
pub const MOST_ORDERS: usize = 64;

/// A stretch of the program's memory.
#[derive(Clone, Copy, Debug, Default)]
pub struct Span {
    pub at: u32,
    pub bytes: u32,
}

/// A question to a device that is neither reading nor writing.
#[derive(Debug)]
pub struct Call {
    pub number: u32,
    pub given: Vec<Span>,
    pub wanted: Vec<Span>,
}

impl Call {
    pub fn given(&self, number: usize) -> Span {
        self.given.get(number).copied().unwrap_or_default()
    }

    pub fn wanted(&self, number: usize) -> Span {
        self.wanted.get(number).copied().unwrap_or_default()
    }
}

/// What a program has open.
#[derive(Clone, Debug)]
pub enum Open {
    /// Titles and who runs.
    Es,
    /// The file system itself.
    Fs,
    File {
        path: String,
        position: u32,
        mode: u32,
    },
    Drive,
    /// Lamps, the power button.
    Stm,
    /// The order here waits until somebody presses a button of the console.
    StmButtons,
    /// The Bluetooth chip.
    Radio,
    /// WiiConnect24, and its clock.
    Messages,
    WorldTime,
}

/// What comes back, and after how many cycles. `None` if not now.
pub type Answer = Option<(i32, u64)>;

/// An answer after the usual time.
pub fn soon(result: i32) -> Answer {
    Some((result, TO_ANSWER))
}

#[derive(Default)]
pub struct Ios {
    pub(super) files: Vec<Option<Open>>,
    pub nand: Nand,
    pub drive: Drive,
    pub radio: Radio,
    pub partitions: Vec<Partition>,
    /// The title that runs.
    pub title: u64,
    /// The order that waits for a button of the console.
    pub buttons: Option<u32>,
    /// Orders that waited, and what came of them.
    pub done: Vec<(u32, i32)>,
}

impl Ios {
    pub fn obey(&mut self, console: &mut Console, order: u32) -> Answer {
        let Some(block) = console.ram_block(order, ORDER_BYTES) else {
            console.note(|| format!("an order at {order:08X}"));
            return None;
        };
        let words = block.as_chunks::<4>().0;
        let mut words = words.iter().map(|word| u32::from_be_bytes(*word));
        let [kind, _, file, a, b, c, d, e] = std::array::from_fn(|_| words.next().unwrap_or(0));
        if kind == 1 {
            let path = console.text(Span { at: a, bytes: 64 });
            let result = self.open(console, &path, b);
            return soon(result);
        }
        let Some(mut open) = self.files.get(file as usize).cloned().flatten() else {
            return soon(error::INVALID);
        };
        let span = Span { at: a, bytes: b };
        let answer = match kind {
            2 => {
                self.release(file as i32);
                return soon(0);
            }
            3 => soon(self.read(console, &mut open, span)),
            4 => soon(self.write(console, &mut open, span)),
            5 => soon(self.seek(&mut open, a as i32, b)),
            6 => {
                let call = Call {
                    number: a,
                    given: vec![Span { at: b, bytes: c }],
                    wanted: vec![Span { at: d, bytes: e }],
                };
                self.call(console, &open, &call, order)
            }
            7 => {
                let spans = |from: u32, count: u32, console: &mut Console| -> Vec<Span> {
                    let count = count.min(64);
                    let list = console.bytes(Span {
                        at: d.wrapping_add(from.wrapping_mul(8)),
                        bytes: count * 8,
                    });
                    let words = list.as_chunks::<4>().0.iter();
                    let words: Vec<u32> = words.map(|word| u32::from_be_bytes(*word)).collect();
                    let pairs = words.as_chunks::<2>().0.iter();
                    pairs.map(|&[at, bytes]| Span { at, bytes }).collect()
                };
                let call = Call {
                    number: a,
                    given: spans(0, b, console),
                    wanted: spans(b, c, console),
                };
                self.call(console, &open, &call, order)
            }
            _ => {
                console.note(|| format!("order {kind} of IOS"));
                soon(error::INVALID)
            }
        };
        self.files[file as usize] = Some(open);
        answer
    }

    fn open(&mut self, console: &mut Console, path: &str, mode: u32) -> i32 {
        let open = match path {
            "/dev/es" => Open::Es,
            "/dev/fs" => Open::Fs,
            "/dev/di" => Open::Drive,
            "/dev/stm/immediate" => Open::Stm,
            "/dev/stm/eventhook" => Open::StmButtons,
            "/dev/usb/oh1/57e/305" => Open::Radio,
            "/dev/net/kd/request" => Open::Messages,
            "/dev/net/kd/time" => Open::WorldTime,
            _ if path.starts_with("/dev/") => {
                console.note(|| format!("no {path}"));
                return error::NOT_THERE;
            }
            _ => {
                if self.nand.file(path).is_none() {
                    console.note(|| format!("no file {path}"));
                    return super::fs::NOT_THERE;
                }
                if mode > 3 {
                    return super::fs::INVALID;
                }
                Open::File {
                    path: path.to_owned(),
                    position: 0,
                    mode,
                }
            }
        };
        self.hold(open)
    }

    /// Whether a program has that file open, or one in that folder.
    pub fn is_open(&self, path: &str) -> bool {
        self.files.iter().flatten().any(|open| match open {
            Open::File { path: open, .. } => is_within(open, path),
            _ => false,
        })
    }

    /// Whether a program may still write to one of the files that are kept.
    pub fn writes(&self) -> bool {
        let folder = data_folder(self.title);
        self.files.iter().flatten().any(|open| match open {
            Open::File { path, mode, .. } => mode & WRITES != 0 && is_within(path, &folder),
            _ => false,
        })
    }

    /// Gives something open a number.
    pub(super) fn hold(&mut self, open: Open) -> i32 {
        let place = match self.files.iter().position(Option::is_none) {
            Some(place) => place,
            None if self.files.len() < MOST_FILES => {
                self.files.push(None);
                self.files.len() - 1
            }
            None => return error::TOO_MANY,
        };
        self.files[place] = Some(open);
        place as i32
    }

    pub(super) fn release(&mut self, file: i32) {
        if let Some(place) = self.files.get_mut(file as usize) {
            *place = None;
        }
    }

    fn call(&mut self, console: &mut Console, open: &Open, call: &Call, order: u32) -> Answer {
        match open {
            Open::Es => soon(self.titles(console, call)),
            Open::Fs => soon(self.file_system(console, call)),
            Open::File { path, position, .. } => soon(self.file(console, path, *position, call)),
            Open::Drive => Some(self.drive(console, call)),
            Open::Stm => soon(self.state(console, call)),
            Open::StmButtons => {
                self.buttons = Some(order);
                None
            }
            Open::Radio => self.radio(console, call, order),
            Open::Messages => soon(self.messages(console, call)),
            Open::WorldTime => soon(self.world_time(console, call)),
        }
    }
}

impl Console {
    /// A copy of a stretch of memory; empty if it is not all there.
    pub(super) fn bytes(&mut self, span: Span) -> Vec<u8> {
        self.ram_block(span.at, span.bytes as usize)
            .map(|block| block.to_vec())
            .unwrap_or_default()
    }

    /// The text there, up to its zero.
    pub(super) fn text(&mut self, span: Span) -> String {
        let bytes = self.bytes(span);
        let text = bytes.split(|byte| *byte == 0).next().unwrap_or_default();
        String::from_utf8_lossy(text).into_owned()
    }

    /// As much as shall be read to a stretch of memory, still empty. `None` if that memory is
    /// not all there: programs may ask for more than any computer has.
    pub(super) fn room(&mut self, to: Span, bytes: u32) -> Option<Vec<u8>> {
        let bytes = bytes.min(to.bytes) as usize;
        self.ram_block(to.at, bytes)?;
        Some(vec![0; bytes])
    }

    /// Writes as much as the program wants. Gives how much that was.
    pub(super) fn give(&mut self, span: Span, data: &[u8]) -> u32 {
        let count = data.len().min(span.bytes as usize);
        let Some(block) = self.ram_block(span.at, count) else {
            return 0;
        };
        block.copy_from_slice(&data[..count]);
        self.forget_code(span.at, count as u32);
        count as u32
    }

    pub(super) fn give_words(&mut self, span: Span, words: &[u32]) {
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_be_bytes()).collect();
        self.give(span, &bytes);
    }
}

/// A word of a block, or 0 behind its end.
pub fn word(bytes: &[u8], at: usize) -> u32 {
    let word = bytes.get(at..).and_then(|rest| rest.first_chunk());
    word.map_or(0, |word| u32::from_be_bytes(*word))
}

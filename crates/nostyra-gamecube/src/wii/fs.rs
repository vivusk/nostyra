//! `/dev/fs` and the files behind it. After WiiBrew, "/dev/fs".

use super::ios::{word, Call, Ios, Open, Span};
use super::nand::{Rights, Trouble, BLOCKS, NAMES, READS, WRITES};
use crate::console::Console;

pub const INVALID: i32 = -101;
const FORBIDDEN: i32 = -102;
const EXISTS: i32 = -105;
pub const NOT_THERE: i32 = -106;
const NO_NAMES: i32 = -107;
const NO_BLOCKS: i32 = -108;
const TOO_DEEP: i32 = -110;
const IS_OPEN: i32 = -111;
const NOT_EMPTY: i32 = -115;

const NAME_BYTES: usize = 0x40;

fn number(trouble: Result<(), Trouble>) -> i32 {
    match trouble {
        Ok(()) => 0,
        Err(Trouble::Invalid) => INVALID,
        Err(Trouble::Exists) => EXISTS,
        Err(Trouble::NotThere) => NOT_THERE,
        Err(Trouble::NotEmpty) => NOT_EMPTY,
        Err(Trouble::NoNames) => NO_NAMES,
        Err(Trouble::NoBlocks) => NO_BLOCKS,
        Err(Trouble::TooDeep) => TOO_DEEP,
    }
}

fn text(bytes: &[u8]) -> String {
    let text = bytes.split(|byte| *byte == 0).next().unwrap_or_default();
    String::from_utf8_lossy(text).into_owned()
}

/// The block with which files are made: owner, group, path, rights.
fn description(bytes: &[u8]) -> (String, Rights) {
    let byte = |at: usize| bytes.get(at).copied().unwrap_or(0);
    let rights = Rights {
        owner: word(bytes, 0),
        group: u16::from_be_bytes([byte(4), byte(5)]),
        modes: [byte(0x46), byte(0x47), byte(0x48)],
        attributes: byte(0x49),
    };
    (text(bytes.get(6..0x46).unwrap_or_default()), rights)
}

impl Ios {
    pub fn read(&mut self, console: &mut Console, open: &mut Open, to: Span) -> i32 {
        let Open::File {
            path,
            position,
            mode,
        } = open
        else {
            return INVALID;
        };
        if *mode & READS == 0 {
            return FORBIDDEN;
        }
        let Some(data) = self.nand.file(path) else {
            return NOT_THERE;
        };
        let rest = data.get(*position as usize..).unwrap_or_default();
        let count = console.give(to, rest);
        *position += count;
        count as i32
    }

    pub fn write(&mut self, console: &mut Console, open: &mut Open, from: Span) -> i32 {
        let Open::File {
            path,
            position,
            mode,
        } = open
        else {
            return INVALID;
        };
        if *mode & WRITES == 0 {
            return FORBIDDEN;
        }
        let data = console.bytes(from);
        let result = number(self.nand.write(path, *position as usize, &data));
        if result != 0 {
            return result;
        }
        *position += data.len() as u32;
        data.len() as i32
    }

    pub fn seek(&mut self, open: &mut Open, by: i32, from: u32) -> i32 {
        let Open::File { path, position, .. } = open else {
            return INVALID;
        };
        let bytes = self.nand.file(path).map_or(0, <[u8]>::len) as i64;
        let start = match from {
            0 => 0,
            1 => i64::from(*position),
            2 => bytes,
            _ => return INVALID,
        };
        let new = start + i64::from(by);
        if !(0..=bytes).contains(&new) {
            return INVALID;
        }
        *position = new as u32;
        new as i32
    }

    /// Questions to an open file: its length, and the place in it.
    pub fn file(&mut self, console: &mut Console, path: &str, position: u32, call: &Call) -> i32 {
        if call.number != 11 {
            let number = call.number;
            console.note(|| format!("file question {number}"));
            return INVALID;
        }
        let bytes = self.nand.file(path).map_or(0, <[u8]>::len) as u32;
        console.give_words(call.wanted(0), &[bytes, position]);
        0
    }

    pub fn file_system(&mut self, console: &mut Console, call: &Call) -> i32 {
        let given = console.bytes(call.given(0));
        match call.number {
            // Formatting is not for games.
            1 => INVALID,
            2 => {
                let [used, names] = self.nand.usage("/");
                let free = BLOCKS.saturating_sub(used);
                let free_names = NAMES.saturating_sub(names);
                let numbers = [0x4000, free, used, 0x10, 0x300, free_names, names];
                console.give_words(call.wanted(0), &numbers);
                0
            }
            3 | 9 => {
                let (path, rights) = description(&given);
                number(self.nand.make(&path, rights, call.number == 3))
            }
            4 => {
                let path = text(&given);
                let list = match self.nand.list(&path) {
                    Ok(list) => list,
                    Err(trouble) => return number(Err(trouble)),
                };
                // With a limit there is a list; without, only a number.
                if call.wanted.len() > 1 {
                    let most = word(&console.bytes(call.given(1)), 0) as usize;
                    let list = &list[..list.len().min(most)];
                    let names: Vec<u8> = list
                        .iter()
                        .flat_map(|name| name.bytes().chain([0]))
                        .collect();
                    console.give(call.wanted(0), &names);
                    console.give_words(call.wanted(1), &[list.len() as u32]);
                } else {
                    console.give_words(call.wanted(0), &[list.len() as u32]);
                }
                0
            }
            5 => {
                let (path, rights) = description(&given);
                number(self.nand.set_rights(&path, rights))
            }
            6 => {
                let path = text(&given);
                let Some(node) = self.nand.get(&path) else {
                    return NOT_THERE;
                };
                let rights = node.rights;
                let mut answer = vec![0; 0x4C];
                answer[..4].copy_from_slice(&rights.owner.to_be_bytes());
                answer[4..6].copy_from_slice(&rights.group.to_be_bytes());
                // What is there has a name that fits.
                answer[6..6 + path.len()].copy_from_slice(path.as_bytes());
                answer[0x46..0x49].copy_from_slice(&rights.modes);
                answer[0x49] = rights.attributes;
                console.give(call.wanted(0), &answer);
                0
            }
            7 => {
                let path = text(&given);
                if self.is_open(&path) {
                    return IS_OPEN;
                }
                number(self.nand.remove(&path))
            }
            8 => {
                let (from, to) = given.split_at(given.len().min(NAME_BYTES));
                let [from, to] = [text(from), text(to)];
                if self.is_open(&from) || self.is_open(&to) {
                    return IS_OPEN;
                }
                number(self.nand.rename(&from, &to))
            }
            12 => {
                let path = text(&given);
                if self.nand.get(&path).is_none() {
                    return NOT_THERE;
                }
                let [blocks, names] = self.nand.usage(&path);
                console.give_words(call.wanted(0), &[blocks]);
                console.give_words(call.wanted(1), &[names]);
                0
            }
            13 => 0,
            other => {
                console.note(|| format!("file system question {other}"));
                INVALID
            }
        }
    }
}

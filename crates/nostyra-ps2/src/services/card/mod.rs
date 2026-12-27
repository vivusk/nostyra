//! The memory card service, for programs that use the modules built into the console.
//! Those that bring modules of their own read and write the same card with them, through
//! the serial port.
//!
//! There are two families, which differ in the numbers of their functions and in a few
//! answers: MCMAN with MCSERV, and XMCMAN with XMCSERV. The calls are as ps2sdk's library
//! for cards (libmc) makes them.

mod entry;
mod folder;
mod open;
#[cfg(test)]
mod tests;
mod volume;

use super::{words, Answer};
use crate::bus::RAM_BYTES;
use crate::console::Console;
use crate::side::card::{Card, PAGE};
use open::{Caller, PORTS};
use volume::{result, Outcome, Volume};

pub use open::Desk;

/// Versions of the module for programs and of the one for cards, as they answer to the
/// newer library.
const VERSIONS: [u32; 2] = [0x0208, 0x020B];
/// Cycles for a page on its way to or from the card: as long as its bytes take on the
/// serial port, 74 cycles of the other processor each.
const PAGE_TIME: u64 = PAGE as u64 * 74 * crate::side::RATIO;
/// A card's kind: for this console.
const FOR_THIS_CONSOLE: u32 = 2;

#[derive(Clone, Copy, PartialEq)]
enum Function {
    Start,
    Look,
    Open,
    Close,
    Seek,
    Read,
    Write,
    Flush,
    Enter,
    List,
    Change,
    Delete,
    Format,
    Wipe,
    PlacesLeft,
}

impl Function {
    /// Which one a number means, and whether it is one of the newer family.
    fn from(number: u32) -> Option<(Self, bool)> {
        use Function::*;
        let function = match number {
            0xFE | 0x70 => Start,
            0x01 | 0x78 => Look,
            0x02 | 0x71 => Open,
            0x03 | 0x72 => Close,
            0x04 | 0x75 => Seek,
            0x05 | 0x73 => Read,
            0x06 | 0x74 => Write,
            0x0A | 0x7A => Flush,
            0x0C | 0x7B => Enter,
            0x0D | 0x76 => List,
            0x0E | 0x7C => Change,
            0x0F | 0x79 => Delete,
            0x10 | 0x77 => Format,
            0x11 | 0x80 => Wipe,
            0x12 => PlacesLeft,
            _ => return None,
        };
        Some((function, !(0x70..=0x80).contains(&number)))
    }
}

/// A call, with what it brings. Functions for open files and for the whole card have eight
/// words and sixteen bytes; those with a name have five words and the name.
struct Call<'a> {
    function: Function,
    by: Caller,
    words: [u32; 8],
    bytes: &'a [u8],
    name: &'a [u8],
    /// What it wants out of main memory.
    fetched: &'a [u8],
}

/// Data for main memory: where to, and what.
type Data = Vec<(u32, Vec<u8>)>;

impl Console {
    pub(super) fn serve_cards(&mut self, number: u32, at: u32) -> Answer {
        let Some((function, new)) = Function::from(number) else {
            self.note(|| format!("card function {number:X}"));
            return (words(&[result::DENIED as u32]), Vec::new(), 0);
        };
        if function == Function::Start {
            let [server, cards] = VERSIONS;
            let all = [0, server, cards];
            return (words(&all[..if new { 3 } else { 1 }]), Vec::new(), 0);
        }
        let given: [u32; 8] = std::array::from_fn(|i| self.side.word(at + i as u32 * 4));
        let bytes = self.side.stretch(at + 32, 16).to_vec();
        let name = self.side.stretch(at + 20, 1024);
        let end = name.iter().position(|byte| *byte == 0);
        let name = name[..end.unwrap_or(name.len())].to_vec();
        let fetched = match function {
            Function::Write => self.main_memory(given[6], given[3]),
            Function::Change => self.main_memory(given[4], 64),
            _ => Vec::new(),
        };
        let by = Caller {
            new,
            port: 0,
            now: self.side.time_for_cards(),
        };
        let call = Call {
            function,
            by,
            words: given,
            bytes: &bytes,
            name: &name,
            fetched: &fetched,
        };
        let (desk, cards) = self.side.desk_and_cards();
        let mut pages = 0;
        let (result, data) = match call.with_card(desk, cards, &mut pages) {
            Ok((result, data)) => (result, data),
            Err(error) => (error, Vec::new()),
        };
        (words(&[result as u32]), data, pages * PAGE_TIME)
    }

    fn main_memory(&mut self, at: u32, bytes: u32) -> Vec<u8> {
        let bytes = (bytes as usize).min(RAM_BYTES);
        let part = self.stretch(at & 0x1FFF_FFFF, bytes);
        part.map(|part| part.to_vec()).unwrap_or_default()
    }
}

impl Call<'_> {
    /// Port and slot. The slot is only another one than the first behind a multitap.
    fn place(&self, desk: &Desk) -> Outcome<(usize, u32)> {
        let [first, second, third, ..] = self.words;
        Ok(match self.function {
            Function::Close
            | Function::Seek
            | Function::Read
            | Function::Write
            | Function::Flush => (desk.port_of(first)?, 0),
            Function::Look | Function::Format | Function::Wipe => (second as usize, third),
            _ => (first as usize, second),
        })
    }

    fn with_card(
        mut self,
        desk: &mut Desk,
        cards: &mut [Card],
        pages: &mut u64,
    ) -> Outcome<(i32, Data)> {
        let (port, slot) = self.place(desk)?;
        let card = cards.get_mut(port).filter(|_| port < PORTS && slot == 0);
        let card = card.ok_or(result::NOT_THERE)?;
        self.by.port = port;
        let Some(store) = card.data_mut() else {
            // Whatever was open there is gone with the card.
            desk.emptied(port, false);
            return if self.function == Function::Look {
                Ok((result::NO_CARD, self.looked(0, 0, false)))
            } else {
                Err(result::NOT_THERE)
            };
        };
        let (done, wrote) = match self.function {
            Function::Format => {
                *pages = desk.format(store, self.by);
                (Ok((0, Vec::new())), true)
            }
            Function::Wipe => {
                *pages = Volume::wipe(store).pages;
                desk.emptied(port, false);
                (Ok((0, Vec::new())), true)
            }
            Function::Look => {
                let volume = Volume::open(store);
                let (answer, free) = desk.look(volume.as_ref().map_err(|error| *error), self.by);
                let more = self.looked(FOR_THIS_CONSOLE, free, volume.is_ok());
                (Ok((answer, more)), volume.is_ok_and(|volume| volume.wrote))
            }
            _ => {
                let mut volume = Volume::open(store)?;
                let done = self.on_volume(desk, &mut volume);
                *pages = volume.pages;
                (done, volume.wrote)
            }
        };
        if wrote {
            card.set_changed();
        }
        done
    }

    /// Where the answer to a question for a card goes; only the newer family says there
    /// whether it has a format.
    fn looked(&self, kind: u32, free: u32, has_format: bool) -> Data {
        let to = self.words[7];
        let mut data = vec![(to, words(&[kind, free]))];
        if self.by.new {
            data.push((to.wrapping_add(144), words(&[u32::from(has_format)])));
        }
        data.retain(|_| to != 0);
        data
    }

    fn on_volume(&self, desk: &mut Desk, volume: &mut Volume) -> Outcome<(i32, Data)> {
        let by = self.by;
        let [first, _, flags, size, table, count, to, more] = self.words;
        let mut data = Vec::new();
        let result = match self.function {
            Function::Open => desk.open(volume, by, self.name, flags)?,
            Function::Close => desk.close(volume, by, first)?,
            Function::Seek => desk.seek(volume, first, table as i32, count)?,
            Function::Read => {
                let read = desk.read(volume, first, size)?;
                let bytes = read.len() as u32;
                data.push((to, read));
                if more != 0 {
                    // Everything goes straight to its place: nothing is left for the main
                    // processor to copy.
                    data.push((more, vec![0; 16]));
                }
                bytes
            }
            Function::Write => {
                // Up to sixteen bytes before the first whole ones come with the call.
                let begin = &self.bytes[..(count as usize).min(self.bytes.len())];
                desk.write(volume, by, first, &[begin, self.fetched].concat())?
            }
            // Every call leaves the card as it is to be.
            Function::Flush => 0,
            Function::Enter => {
                let (result, mut path) = desk.enter(volume, by, self.name);
                path.push(0);
                if table != 0 {
                    data.push((table, path));
                }
                return Ok((result, data));
            }
            Function::List => {
                let list = desk.list(volume, by, self.name, flags != 0, size)?;
                data.push((table, list.concat()));
                list.len() as u32
            }
            Function::Change => {
                let to = self.fetched.first_chunk().ok_or(result::DENIED)?;
                desk.change(volume, by, self.name, flags, to)?
            }
            Function::Delete => desk.delete(volume, by, self.name)?,
            Function::PlacesLeft => desk.places_left(volume, by, self.name)?,
            Function::Start | Function::Look | Function::Format | Function::Wipe => 0,
        };
        Ok((result as i32, data))
    }
}

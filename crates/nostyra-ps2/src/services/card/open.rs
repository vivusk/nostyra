//! What programs do with a card: open files, folders they are in, lists they go through.
//! What each call gives in which case is measured: the same program ran with the console's
//! own modules in PCEE2, with a disc's modules here, and with this.

use super::entry::{mode, Entry, Time};
use super::folder::{first_folder, Found, Place};
use super::volume::{result, Outcome, Volume, CLUSTER, NOTHING};

const FILES: usize = 3;
pub const PORTS: usize = 2;

/// How a file is opened.
mod flag {
    pub const READ: u32 = 0x0001;
    pub const WRITE: u32 = 0x0002;
    pub const FOLDER: u32 = 0x0040;
    pub const CREATE: u32 = 0x0200;
    /// Kept in the entry of a new file: for a PocketStation, from a PlayStation, hidden.
    pub const KEPT: u32 = 0x3800;
}

/// What to change of an entry.
mod change {
    pub const CREATED: u32 = 0x01;
    pub const MODIFIED: u32 = 0x02;
    pub const MODE: u32 = 0x04;
    pub const OWN_WORD: u32 = 0x08;
    pub const NAME: u32 = 0x10;
}
/// What a change gives if there is nothing with this name, and if there is not even the
/// folder.
const NOTHING_TO_CHANGE: u32 = 1;
const NO_FOLDER: u32 = 2;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Open {
    used: bool,
    port: u8,
    place: Place,
    flags: u32,
    written: bool,
    at: u32,
}

kept!(Open {
    used,
    port,
    place,
    flags,
    written,
    at
});

/// A list that is given in parts.
#[derive(Clone, Default, PartialEq, Debug)]
struct List {
    path: Vec<u8>,
    given: u32,
}

kept!(List { path, given });

/// What the modules remember between two calls.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Desk {
    files: [Open; FILES],
    /// The folder that a program is in, by its first cluster.
    here: [u32; PORTS],
    /// What the last question for a card gave: nothing yet, or a card without a format (1)
    /// or with one (2).
    seen: [u8; PORTS],
    list: List,
}

kept!(Desk {
    files,
    here,
    seen,
    list
});

/// Who calls: which family of modules, which port, and when.
#[derive(Clone, Copy)]
pub struct Caller {
    pub new: bool,
    pub port: usize,
    pub now: Time,
}

/// The way to a folder without the slashes at its end, however many; a single one is the
/// first folder.
fn without_slashes(path: &[u8]) -> &[u8] {
    let end = path.iter().rposition(|byte| *byte != b'/');
    &path[..end.map_or(1, |at| at + 1)]
}

impl Desk {
    /// Whether this may have come out of a program: see `state`. What it says of a card is
    /// looked at again with every call.
    pub fn is_possible(&self) -> bool {
        self.files.iter().all(|file| file.at <= i32::MAX as u32)
    }

    /// The answer to the question for a card, and the clusters that are free.
    pub fn look(&mut self, card: Outcome<&Volume>, by: Caller) -> (i32, u32) {
        let (now, free) = match card {
            Ok(volume) => (2, volume.free(usize::MAX).map_or(0, |free| free.len())),
            Err(result::NO_FORMAT) => (1, 0),
            Err(_) => (0, 0),
        };
        let before = std::mem::replace(&mut self.seen[by.port], now);
        let answer = match (now, before) {
            (0, _) => result::NO_CARD,
            (2, 2) => 0,
            (2, _) => result::CHANGED,
            // The newer ones say this once; whoever asks again has been told.
            (_, 1) if by.new => 0,
            _ => result::NO_FORMAT,
        };
        (answer, free as u32)
    }

    /// Everything on a card is gone.
    pub fn emptied(&mut self, port: usize, has_format: bool) {
        for file in &mut self.files {
            if usize::from(file.port) == port {
                file.used = false;
            }
        }
        self.here[port] = 0;
        self.seen[port] = if has_format { 2 } else { 0 };
    }

    pub fn format(&mut self, card: &mut [u8], by: Caller) -> u64 {
        self.emptied(by.port, true);
        Volume::format(card, &first_folder(by.now)).pages
    }

    fn find(&self, card: &Volume, by: Caller, path: &[u8]) -> Outcome<Found> {
        card.find(self.here[by.port], path, by.new)
    }

    fn existing(&self, card: &Volume, by: Caller, path: &[u8]) -> Outcome<(Place, Box<Entry>)> {
        match self.find(card, by, path)? {
            Found::Entry(place, entry) => Ok((place, entry)),
            Found::Missing(..) => Err(result::NO_ENTRY),
        }
    }

    fn is_open(&self, by: Caller, place: Place, flags: u32) -> bool {
        self.files.iter().any(|file| {
            let same = usize::from(file.port) == by.port && file.place == place;
            file.used && same && file.flags & flags == flags
        })
    }

    pub fn open(&mut self, card: &mut Volume, by: Caller, path: &[u8], flags: u32) -> Outcome<u32> {
        if path.is_empty() && by.new {
            return Err(result::NO_ENTRY);
        }
        // Whoever makes a file may write it.
        let creates = flags & flag::CREATE != 0;
        let flags = if creates { flags | flag::WRITE } else { flags };
        let found = self.find(card, by, path)?;
        let kept = flags & flag::KEPT;
        // The older modules make nothing that they would not see.
        let kept = if by.new { kept } else { kept & !0x2000 } as u16;
        if let Found::Missing(_, name) = &found {
            let forbidden = |byte: &u8| *byte < 32 || b"?*".contains(byte);
            if !by.new && name.iter().any(forbidden) {
                return Err(result::NO_ENTRY);
            }
        }
        if flags & flag::FOLDER != 0 {
            let Found::Missing(folder, name) = found else {
                return Err(result::NO_ENTRY);
            };
            card.add(folder, &name, mode::NEW_FOLDER | kept, by.now)?;
            return Ok(0);
        }
        let number = self.files.iter().position(|file| !file.used);
        let number = number.ok_or(result::TOO_MANY)?;
        let place = match found {
            Found::Missing(folder, name) if creates => {
                card.add(folder, &name, mode::NEW_FILE | kept, by.now)?.0
            }
            Found::Missing(..) => return Err(result::NO_ENTRY),
            Found::Entry(place, entry) if entry.is_folder() => place,
            Found::Entry(place, mut entry) => {
                let writes = flags & flag::WRITE != 0;
                let may_write = entry.mode() & mode::WRITEABLE != 0;
                // Only the older ones look whether it may be read.
                let may_read = by.new || entry.mode() & mode::READABLE != 0;
                let reads = flags & flag::READ != 0;
                let taken = writes && self.is_open(by, place, flag::WRITE);
                if writes && !may_write || reads && !may_read || taken {
                    return Err(result::DENIED);
                }
                if creates {
                    let old = entry.cluster();
                    entry.set_mode(mode::NEW_FILE | kept);
                    entry.set_length(0);
                    entry.set_cluster(NOTHING);
                    entry.set_created(by.now);
                    entry.set_modified(by.now);
                    card.set_entry(place, &entry)?;
                    card.release(old)?;
                }
                place
            }
        };
        self.files[number] = Open {
            used: true,
            port: by.port as u8,
            place,
            flags,
            written: creates,
            at: 0,
        };
        Ok(number as u32)
    }

    /// The port of an open file.
    pub fn port_of(&self, number: u32) -> Outcome<usize> {
        let file = self.files.get(number as usize);
        let file = file.filter(|file| file.used).ok_or(result::DENIED)?;
        Ok(usize::from(file.port) % PORTS)
    }

    /// An open file that is no folder and may be used like this.
    fn file(&mut self, card: &Volume, number: u32, flags: u32) -> Outcome<(&mut Open, Entry)> {
        self.port_of(number)?;
        let file = &mut self.files[number as usize];
        let entry = card.entry(file.place)?;
        if file.flags & flags != flags || entry.is_folder() || !entry.exists() {
            return Err(result::DENIED);
        }
        Ok((file, entry))
    }

    pub fn close(&mut self, card: &mut Volume, by: Caller, number: u32) -> Outcome<u32> {
        self.port_of(number)?;
        let file = std::mem::take(&mut self.files[number as usize]);
        if file.written && by.new {
            let mut entry = card.entry(file.place)?;
            if entry.exists() && !entry.is_folder() {
                entry.set_mode(entry.mode() | mode::CLOSED);
                card.set_entry(file.place, &entry)?;
            }
        }
        Ok(0)
    }

    /// From the beginning (0), from the end (2), or from where it is.
    pub fn seek(&mut self, card: &Volume, number: u32, by: i32, origin: u32) -> Outcome<u32> {
        self.port_of(number)?;
        let file = &mut self.files[number as usize];
        let from = match origin {
            0 => 0,
            2 => card.entry(file.place)?.length(),
            _ => file.at,
        };
        file.at = (i64::from(from) + i64::from(by)).clamp(0, i64::from(i32::MAX)) as u32;
        Ok(file.at)
    }

    pub fn read(&mut self, card: &mut Volume, number: u32, bytes: u32) -> Outcome<Vec<u8>> {
        let (file, entry) = self.file(card, number, flag::READ)?;
        if entry.mode() & mode::READABLE == 0 {
            return Err(result::DENIED);
        }
        let end = file.at.saturating_add(bytes).min(entry.length());
        if file.at >= end {
            return Ok(Vec::new());
        }
        let first = file.at as usize / CLUSTER;
        let count = (end as usize).div_ceil(CLUSTER) - first;
        let chain = card.chain(entry.cluster())?;
        let mut out = Vec::new();
        for cluster in chain.iter().skip(first).take(count) {
            out.extend(card.cluster(*cluster)?);
        }
        card.pages += 2 * count as u64;
        let skip = (file.at as usize % CLUSTER).min(out.len());
        out.drain(..skip);
        out.truncate((end - file.at) as usize);
        file.at += out.len() as u32;
        Ok(out)
    }

    /// Writes as much as there is room for. A full card closes the file.
    pub fn write(
        &mut self,
        card: &mut Volume,
        by: Caller,
        number: u32,
        data: &[u8],
    ) -> Outcome<u32> {
        let (file, mut entry) = self.file(card, number, flag::WRITE)?;
        if data.is_empty() {
            return Ok(0);
        }
        let (at, length) = (file.at as usize, entry.length() as usize);
        let mut chain = card.chain(entry.cluster())?;
        let had = chain.len();
        let wanted = (at + data.len()).div_ceil(CLUSTER).saturating_sub(had);
        let new = card.free(wanted)?;
        let is_full = new.len() < wanted;
        chain.extend(&new);
        let end = (at + data.len()).min(chain.len() * CLUSTER);
        if end <= at {
            file.used = false;
            return Err(result::FULL);
        }
        // Whatever lies between the old end and a place further on is 0, not what the
        // clusters held before.
        let from = at.min(length);
        let touched = chain.iter().enumerate().take(end.div_ceil(CLUSTER));
        for (i, cluster) in touched.skip(from / CLUSTER) {
            let mut content = if i < had {
                card.cluster(*cluster)?
            } else {
                vec![0; CLUSTER]
            };
            for (here, byte) in (i * CLUSTER..).zip(&mut content) {
                if (at..end).contains(&here) {
                    *byte = data[here - at];
                } else if here >= length {
                    *byte = 0;
                }
            }
            card.set_cluster(*cluster, &content)?;
        }
        // First the content, then what leads to it.
        card.commit();
        card.link(&new, had.checked_sub(1).map(|last| chain[last]))?;
        if had == 0 && !new.is_empty() {
            entry.set_cluster(new[0]);
        }
        entry.set_length(length.max(end) as u32);
        entry.set_mode(entry.mode() & !mode::CLOSED);
        entry.set_modified(by.now);
        card.set_entry(file.place, &entry)?;
        file.at = end as u32;
        file.written = true;
        if is_full {
            self.files[number as usize].used = false;
            return Err(result::FULL);
        }
        Ok(data.len() as u32)
    }

    pub fn delete(&mut self, card: &mut Volume, by: Caller, path: &[u8]) -> Outcome<u32> {
        let last = path.rsplit(|byte| *byte == b'/').next().unwrap_or_default();
        let (place, entry) = self.existing(card, by, path)?;
        if place.index < 2 || matches!(last, b"" | b"." | b"..") {
            return Err(result::NO_ENTRY);
        }
        // The newer ones delete what may not be written, too.
        let may_go = by.new || entry.mode() & mode::WRITEABLE != 0;
        if !may_go || self.is_open(by, place, 0) {
            return Err(result::DENIED);
        }
        card.delete(place, &entry, by.now)?;
        Ok(0)
    }

    /// Goes into a folder; without a name it stays. Gives the way to where it is then.
    pub fn enter(&mut self, card: &Volume, by: Caller, path: &[u8]) -> (i32, Vec<u8>) {
        let here = &mut self.here[by.port];
        let found = match card.find(*here, path, by.new) {
            Ok(Found::Entry(_, entry)) if entry.is_folder() => {
                *here = Volume::inside(&entry);
                0
            }
            Ok(_) => result::NO_ENTRY,
            Err(error) => error,
        };
        match card.path_of(*here) {
            Ok(path) => (found, path),
            // The folder is gone.
            Err(error) => (found.min(error), Vec::new()),
        }
    }

    /// At most `most` entries of a folder that fit the last name of `path`; `more` goes on
    /// where the last list ended.
    pub fn list(
        &mut self,
        card: &Volume,
        by: Caller,
        path: &[u8],
        more: bool,
        most: u32,
    ) -> Outcome<Vec<[u8; 64]>> {
        if more && self.list.path != path {
            // Nothing is left of another list. Without any the older ones complain.
            return if self.list.path.is_empty() && !by.new {
                Err(result::NO_ENTRY)
            } else {
                Ok(Vec::new())
            };
        }
        let before = std::mem::take(&mut self.list);
        let cut = path.iter().rposition(|byte| *byte == b'/');
        let (way, pattern) = match cut {
            Some(at) => (without_slashes(&path[..=at]), &path[at + 1..]),
            None => (&path[..0], path),
        };
        let folder = match self.find(card, by, way)? {
            Found::Entry(_, entry) if entry.is_folder() => Volume::inside(&entry),
            _ => return Err(result::NO_ENTRY),
        };
        let all = card.list(folder, pattern, by.new)?;
        let given = if more { before.given as usize } else { 0 };
        let part: Vec<_> = all.into_iter().skip(given).take(most as usize).collect();
        self.list = List {
            path: path.to_vec(),
            given: (given + part.len()) as u32,
        };
        Ok(part)
    }

    /// Changes what `flags` names to what `to` has, which looks like an entry of a list.
    pub fn change(
        &mut self,
        card: &mut Volume,
        by: Caller,
        path: &[u8],
        flags: u32,
        to: &[u8; 64],
    ) -> Outcome<u32> {
        let (place, mut entry) = match self.find(card, by, path) {
            Ok(Found::Entry(place, entry)) => (place, entry),
            Ok(Found::Missing(..)) => return Ok(NOTHING_TO_CHANGE),
            Err(result::NO_ENTRY) => return Ok(NO_FOLDER),
            Err(error) => return Err(error),
        };
        let time = |at: usize| std::array::from_fn(|i| to[at + i]);
        if flags & change::NAME != 0 && by.new {
            let end = to[32..].iter().position(|byte| *byte == 0);
            card.rename(place, &to[32..][..end.unwrap_or(32)])?;
            return Ok(0);
        }
        if flags & change::CREATED != 0 {
            entry.set_created(time(0));
        }
        if flags & change::MODIFIED != 0 {
            entry.set_modified(time(8));
        }
        if flags & change::MODE != 0 {
            let new = u16::from_le_bytes([to[20], to[21]]);
            let kept = entry.mode() & !mode::CHANGEABLE;
            entry.set_mode(kept | new & mode::CHANGEABLE);
        }
        if flags & change::OWN_WORD != 0 {
            entry.set_own_word(u32::from_le_bytes([to[24], to[25], to[26], to[27]]));
        }
        card.set_entry(place, &entry)?;
        Ok(0)
    }

    /// How many files a folder can take without using more room.
    pub fn places_left(&self, card: &Volume, by: Caller, path: &[u8]) -> Outcome<u32> {
        let (_, entry) = self.existing(card, by, path)?;
        if entry.is_folder() {
            card.places_left(Volume::inside(&entry))
        } else {
            Ok(0)
        }
    }
}

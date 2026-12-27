//! Folders on a memory card, and the paths to what is in them.

use super::entry::{mode, Entry, Time, ENTRY, NAME};
use super::volume::{result, Outcome, Volume, CLUSTER, NOTHING};

/// Which entry of which folder; the folder by its first cluster.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Place {
    pub folder: u32,
    pub index: u32,
}

kept!(Place { folder, index });

/// The first folder: its own entry is the first one in it.
const ROOT: Place = Place {
    folder: 0,
    index: 0,
};

/// Whether a name fits a pattern with `?` and `*`.
fn fits(pattern: &[u8], name: &[u8]) -> bool {
    let (mut p, mut n) = (0, 0);
    // Where to try again: behind the last star, with one more letter for it.
    let mut again = None;
    while n < name.len() {
        match pattern.get(p) {
            Some(b'*') => {
                again = Some((p + 1, n + 1));
                p += 1;
            }
            Some(letter) if *letter == b'?' || *letter == name[n] => (p, n) = (p + 1, n + 1),
            _ => match again {
                Some((star, from)) => {
                    (p, n) = (star, from);
                    again = Some((star, from + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|letter| *letter == b'*')
}

/// What a path leads to.
pub enum Found {
    Entry(Place, Box<Entry>),
    /// Everything but the last name is there.
    Missing(u32, Vec<u8>),
}

/// The content of the first folder of an empty card.
pub fn first_folder(now: Time) -> Vec<u8> {
    let mut own = Entry::new(mode::NEW_FOLDER, b".", now);
    own.set_length(2);
    let parent = Entry::new(0xA426, b"..", now);
    [own.0, parent.0].concat()
}

/// The two names of folders that lead to themselves and up.
fn is_dots(name: &[u8]) -> bool {
    matches!(name, b"." | b"..")
}

impl Volume<'_> {
    pub fn entry(&self, place: Place) -> Outcome<Entry> {
        let chain = self.chain(place.folder)?;
        self.entry_in(&chain, place.index)
    }

    fn entry_in(&self, chain: &[u32], index: u32) -> Outcome<Entry> {
        let cluster = chain.get(index as usize / 2).ok_or(result::NO_ENTRY)?;
        let data = self.cluster(*cluster)?;
        let mut entry = Entry([0; ENTRY]);
        entry
            .0
            .copy_from_slice(&data[index as usize % 2 * ENTRY..][..ENTRY]);
        Ok(entry)
    }

    pub fn set_entry(&mut self, place: Place, entry: &Entry) -> Outcome<()> {
        let chain = self.chain(place.folder)?;
        let cluster = chain
            .get(place.index as usize / 2)
            .ok_or(result::NO_ENTRY)?;
        let mut data = self.cluster(*cluster)?;
        data[place.index as usize % 2 * ENTRY..][..ENTRY].copy_from_slice(&entry.0);
        self.set_cluster(*cluster, &data)?;
        self.commit();
        Ok(())
    }

    /// Where the entry of a folder itself is. Fails if the folder is gone.
    fn home(&self, folder: u32) -> Outcome<(Place, Entry)> {
        if folder == ROOT.folder {
            return Ok((ROOT, self.entry(ROOT)?));
        }
        let own = self.entry_in(&[folder], 0)?;
        let place = Place {
            folder: own.cluster(),
            index: own.word(20),
        };
        let entry = self.entry(place)?;
        let leads_back = entry.cluster() == folder && place.index >= 2;
        if entry.exists() && entry.is_folder() && leads_back {
            Ok((place, entry))
        } else {
            Err(result::NO_ENTRY)
        }
    }

    /// The entries of a folder that exist, without the two that every one has.
    pub fn children(&self, folder: u32) -> Outcome<Vec<(Place, Entry)>> {
        let length = self.home(folder)?.1.length();
        let chain = self.chain(folder)?;
        let end = length.min(chain.len() as u32 * 2);
        let mut children = Vec::new();
        for index in 2..end {
            let entry = self.entry_in(&chain, index)?;
            if entry.exists() {
                children.push((Place { folder, index }, entry));
            }
        }
        Ok(children)
    }

    /// The older modules do not see hidden entries.
    fn look_up(&self, folder: u32, name: &[u8], hidden: bool) -> Outcome<Option<(Place, Entry)>> {
        match name {
            b"." => return self.home(folder).map(Some),
            b".." => {
                let place = self.home(folder)?.0;
                return self.home(place.folder).map(Some);
            }
            _ => {}
        }
        let name = &name[..name.len().min(NAME)];
        let mut children = self.children(folder)?.into_iter();
        Ok(children.find(|(_, entry)| {
            entry.name() == name && (hidden || entry.mode() & mode::HIDDEN == 0)
        }))
    }

    /// Follows a path from `here`, or from the first folder if it begins with a slash. One
    /// slash at its end changes nothing for what is there; nothing new can be named so.
    pub fn find(&self, here: u32, path: &[u8], hidden: bool) -> Outcome<Found> {
        let (mut folder, path) = match path.strip_prefix(b"/") {
            Some(rest) => (ROOT.folder, rest),
            None => (here, path),
        };
        let (path, must_exist) = match path.strip_suffix(b"/") {
            Some(path) => (path, true),
            None => (path, false),
        };
        if path.is_empty() {
            let (place, entry) = self.home(folder)?;
            return Ok(Found::Entry(place, Box::new(entry)));
        }
        let mut names = path.split(|byte| *byte == b'/').peekable();
        while let Some(name) = names.next() {
            if name.is_empty() {
                break;
            }
            let found = self.look_up(folder, name, hidden)?;
            if names.peek().is_none() {
                match found {
                    Some((place, entry)) => return Ok(Found::Entry(place, Box::new(entry))),
                    None if must_exist => break,
                    None => return Ok(Found::Missing(folder, name.to_vec())),
                }
            }
            match found {
                Some((_, entry)) if entry.is_folder() => folder = Self::inside(&entry),
                _ => break,
            }
        }
        Err(result::NO_ENTRY)
    }

    /// The first cluster of a folder whose entry this is.
    pub fn inside(entry: &Entry) -> u32 {
        // The first folder's own entry has 0 there, which is where it is.
        entry.cluster()
    }

    /// The names from the first folder to this one.
    pub fn path_of(&self, folder: u32) -> Outcome<Vec<u8>> {
        let mut path = Vec::new();
        let mut folder = folder;
        while folder != ROOT.folder {
            let (place, entry) = self.home(folder)?;
            path = [b"/", entry.name(), &path].concat();
            if path.len() > 1000 {
                return Err(result::NO_ENTRY);
            }
            folder = place.folder;
        }
        if path.is_empty() {
            path.push(b'/');
        }
        Ok(path)
    }

    /// Puts something new into a folder. A new folder gets its own content first.
    pub fn add(
        &mut self,
        folder: u32,
        name: &[u8],
        mode: u16,
        now: Time,
    ) -> Outcome<(Place, Entry)> {
        let (home, mut own) = self.home(folder)?;
        let chain = self.chain(folder)?;
        let length = own.length().clamp(2, chain.len() as u32 * 2);
        let gone = |index: &u32| {
            let entry = self.entry_in(&chain, *index);
            entry.is_ok_and(|entry| !entry.exists())
        };
        let index = (2..length).find(gone).unwrap_or(length);
        let grows = index as usize / 2 == chain.len();
        let is_folder = mode & mode::FOLDER != 0;
        let wanted = usize::from(grows) + usize::from(is_folder);
        let free = self.free(wanted)?;
        if free.len() < wanted {
            return Err(result::FULL);
        }
        let mut entry = Entry::new(mode, name, now);
        entry.set_cluster(NOTHING);
        if is_folder {
            let cluster = free[wanted - 1];
            let mut first = Entry::new(mode::NEW_FOLDER, b".", now);
            first.set_cluster(folder);
            first.set_word(20, index);
            // The way up is what the folder above has as its own.
            let mut second = self.entry_in(&chain, 0)?;
            second.set_mode(mode::NEW_FOLDER);
            second.set_length(0);
            second.set_name(b"..");
            self.set_cluster(cluster, &[first.0, second.0].concat())?;
            self.commit();
            self.link(&[cluster], None)?;
            entry.set_cluster(cluster);
            entry.set_length(2);
        }
        let place = Place { folder, index };
        if grows {
            let cluster = free[0];
            let mut data = vec![0xFF; CLUSTER];
            data[..ENTRY].copy_from_slice(&entry.0);
            self.set_cluster(cluster, &data)?;
            self.commit();
            self.link(&[cluster], chain.last().copied())?;
        } else {
            self.set_entry(place, &entry)?;
        }
        // Until this is changed nobody sees an entry behind the others.
        own.set_length(length.max(index + 1));
        own.set_modified(now);
        self.set_entry(home, &own)?;
        Ok((place, entry))
    }

    pub fn delete(&mut self, place: Place, entry: &Entry, now: Time) -> Outcome<()> {
        if entry.is_folder() && !self.children(entry.cluster())?.is_empty() {
            return Err(result::NOT_EMPTY);
        }
        let mut gone = entry.clone();
        gone.set_mode(entry.mode() & !mode::EXISTS);
        self.set_entry(place, &gone)?;
        self.release(entry.cluster())?;
        let (home, mut own) = self.home(place.folder)?;
        own.set_modified(now);
        self.set_entry(home, &own)
    }

    pub fn rename(&mut self, place: Place, name: &[u8]) -> Outcome<()> {
        // A name is a letter shorter here than when something is made.
        let name = &name[..name.len().min(NAME - 1)];
        let is_free = !name.is_empty()
            && !is_dots(name)
            && !name.contains(&b'/')
            && self.look_up(place.folder, name, true)?.is_none();
        if place.index < 2 || !is_free {
            return Err(result::NO_ENTRY);
        }
        let mut entry = self.entry(place)?;
        entry.set_name(name);
        self.set_entry(place, &entry)
    }

    /// Everything in a folder that fits a pattern, as programs get it, in the folder's own
    /// order. The first folder does not show the two entries that lead to itself.
    pub fn list(&self, folder: u32, pattern: &[u8], hidden: bool) -> Outcome<Vec<[u8; 64]>> {
        let mut list = Vec::new();
        if folder != ROOT.folder {
            let (place, own) = self.home(folder)?;
            let above = self.home(place.folder)?.1;
            for (name, entry) in [(&b"."[..], own), (b"..", above)] {
                if fits(pattern, name) {
                    list.push(entry.listed(name));
                }
            }
        }
        for (_, entry) in self.children(folder)? {
            if fits(pattern, entry.name()) && (hidden || entry.mode() & mode::HIDDEN == 0) {
                list.push(entry.listed(entry.name()));
            }
        }
        Ok(list)
    }

    /// How many entries a folder can take before it needs another cluster.
    pub fn places_left(&self, folder: u32) -> Outcome<u32> {
        let used = self.children(folder)?.len() + 2;
        Ok((self.chain(folder)?.len() * 2).saturating_sub(used) as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::fits;

    #[test]
    fn patterns() {
        for (pattern, name, right) in [
            ("*", "", true),
            ("*", "abc", true),
            ("a*c", "abcbc", true),
            ("a*c", "abcb", false),
            ("?", "a", true),
            ("?", "", false),
            ("??*", "a", false),
            ("", "", true),
            ("", "a", false),
            ("abc", "abc", true),
            ("abc", "ABC", false),
            ("*a*b", "xaxbxab", true),
        ] {
            assert_eq!(
                fits(pattern.as_bytes(), name.as_bytes()),
                right,
                "{pattern} {name}"
            );
        }
    }
}

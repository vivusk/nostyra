//! Saved games: what `sceUtilitySavedata` does with the memory stick. How it asks the player is
//! in `dialog.rs`.
//!
//! A saved game is a directory in `PSP/SAVEDATA` with the name of the game and that of the save.
//! Its files are written as they are, and its `PARAM.SFO` says so. Files that are encrypted can
//! not be read here, and are never written over.

use super::dates::date;
use super::files::CLUSTER;
use super::utility::seconds;
use crate::console::Console;
use crate::disc::Entry;
use crate::names::unescape;
use crate::sfo::Sfo;

pub mod mode {
    pub const AUTOLOAD: u32 = 0;
    pub const AUTOSAVE: u32 = 1;
    pub const LOAD: u32 = 2;
    pub const SAVE: u32 = 3;
    pub const LIST_LOAD: u32 = 4;
    pub const LIST_SAVE: u32 = 5;
    pub const LIST_DELETE: u32 = 6;
    pub const DELETE_ALL: u32 = 7;
    pub const SIZES: u32 = 8;
    pub const AUTODELETE: u32 = 9;
    pub const DELETE: u32 = 10;
    pub const LIST: u32 = 11;
    pub const FILES: u32 = 12;
    pub const MAKE_SECURE: u32 = 13;
    pub const MAKE: u32 = 14;
    pub const READ_SECURE: u32 = 15;
    pub const READ: u32 = 16;
    pub const WRITE_SECURE: u32 = 17;
    pub const WRITE: u32 = 18;
    pub const ERASE_SECURE: u32 = 19;
    pub const ERASE: u32 = 20;
    pub const DELETE_DATA: u32 = 21;
    pub const GET_SIZE: u32 = 22;
}

/// Results. PPSSPP gives the same ones for the same calls.
pub mod result {
    pub const DONE: u32 = 0;
    pub const CANCELLED: u32 = 1;
    /// Loading a whole save, and reading one file of it, have their own numbers.
    pub const LOAD_BROKEN: u32 = 0x8011_0306;
    pub const LOAD_NO_DATA: u32 = 0x8011_0307;
    pub const LOAD_NO_FILE: u32 = 0x8011_0309;
    pub const READ_BROKEN: u32 = 0x8011_0326;
    pub const READ_NO_DATA: u32 = 0x8011_0327;
    pub const READ_NO_FILE: u32 = 0x8011_0329;
    pub const DELETE_NO_DATA: u32 = 0x8011_0347;
    pub const CAN_NOT_SAVE: u32 = 0x8011_0383;
    pub const SIZES_NO_DATA: u32 = 0x8011_03C7;
}

const ROOT: &str = "PSP/SAVEDATA";
const SFO: &str = "PARAM.SFO";
const ENCRYPTED: &str = "This save is encrypted, so Nostyra can neither load it nor save over it.";
const UNREADABLE: &str =
    "The PARAM.SFO of this save cannot be read, so Nostyra does not save over it.";
/// More names than any program has in its list.
const MOST_NAMES: u32 = 512;
/// The files that belong to the system: their names, and where the parameters have them.
const PICTURES: [(&str, u32); 4] = [
    ("ICON0.PNG", 1412),
    ("ICON1.PMF", 1428),
    ("PIC1.PNG", 1444),
    ("SND0.AT3", 1460),
];

/// What a program asks for.
pub struct Request {
    /// Where it is in memory.
    pub at: u32,
    pub mode: u32,
    game: String,
    pub save: String,
    file: String,
    data: u32,
    room: u32,
    size: u32,
    /// Of the lists that the program shows.
    names: Vec<String>,
}

/// Whether a name fits a pattern with `?` for any letter and `*` for any number of them.
fn fits(pattern: &[u8], name: &[u8]) -> bool {
    // Where to go on if what follows the last star does not fit.
    let (mut p, mut n, mut star) = (0, 0, None);
    while n < name.len() {
        match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&letter) if letter == b'?' || letter.eq_ignore_ascii_case(&name[n]) => {
                p += 1;
                n += 1;
            }
            _ => match &mut star {
                Some((at, from)) => {
                    *from += 1;
                    (p, n) = (*at + 1, *from);
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&letter| letter == b'*')
}

/// A size as programs show it, in eight bytes.
fn size_text(kilobytes: u64) -> [u8; 8] {
    let text = match kilobytes {
        0..1024 => format!("{kilobytes} KB"),
        1024..0x10_0000 => format!("{} MB", kilobytes >> 10),
        _ => format!("{} GB", kilobytes >> 20),
    };
    let mut bytes = [0; 8];
    for (to, from) in bytes[..7].iter_mut().zip(text.bytes()) {
        *to = from;
    }
    bytes
}

/// Our own limit: real ones have about five kilobytes. Of a larger one, only the start is
/// read, and if the parameters are not in there, the save is not written over.
const MOST_SFO: u32 = 0x1_0000;
const KILOBYTES: u32 = CLUSTER / 1024;

impl Console {
    pub fn savedata_request(&self) -> Request {
        let at = self.kernel.savedata.parameters;
        let list = self.read_word(at.wrapping_add(96));
        let name = |i: u32| self.read_name(list.wrapping_add(20 * i), 20);
        let names = (0..MOST_NAMES)
            .map(name)
            .take_while(|name| !name.is_empty());
        Request {
            at,
            mode: self.read_word(at.wrapping_add(48)),
            game: self.read_name(at.wrapping_add(60), 13),
            save: self.read_name(at.wrapping_add(76), 20),
            file: self.read_name(at.wrapping_add(100), 13),
            data: self.read_word(at.wrapping_add(116)),
            room: self.read_word(at.wrapping_add(120)),
            size: self.read_word(at.wrapping_add(124)),
            names: names.collect(),
        }
    }

    /// The saves of a list: all that the program names, or those of the game.
    pub fn savedata_names(&self, request: &Request, only_existing: bool) -> Vec<String> {
        let mut names = request.names.clone();
        if names.is_empty() {
            names = self.saves_of(&request.game);
        }
        if only_existing {
            names.retain(|name| self.has_save(request, name));
        }
        names
    }

    fn saves_of(&self, game: &str) -> Vec<String> {
        let entries = self.stick.list(ROOT).into_iter();
        let entries = entries.filter(|entry| entry.is_directory);
        entries
            .filter_map(|entry| {
                let (start, name) = entry.name.split_at_checked(game.len())?;
                start.eq_ignore_ascii_case(game).then(|| name.to_owned())
            })
            .collect()
    }

    fn folder_of(request: &Request, save: &str) -> String {
        format!("{ROOT}/{}{save}", request.game)
    }

    pub fn has_save(&self, request: &Request, save: &str) -> bool {
        // Without a name it would be all of them.
        let is_named = !request.game.is_empty() || !save.is_empty();
        is_named && self.stick.is_directory(&Self::folder_of(request, save))
    }

    /// What a save tells about itself, and when it was made.
    pub fn about_save(&mut self, request: &Request, save: &str) -> Option<(Sfo, u64)> {
        let name = format!("{}/{SFO}", Self::folder_of(request, save));
        let time = self.stick.look(&name)?.time?;
        Some((Sfo::read(&self.stick.read(&name, 0, MOST_SFO)?)?, time))
    }

    fn is_encrypted(&mut self, request: &Request, save: &str, file: &str) -> bool {
        let about = self.about_save(request, save);
        about.is_some_and(|(sfo, _)| {
            sfo.is_encrypted
                && sfo
                    .secure
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(file))
        })
    }

    fn block(&mut self, at: u32, size: u32) -> Vec<u8> {
        let size = self.room(at, size);
        self.read_bytes(at, size as usize)
    }

    /// Writes a save, or one more file of it.
    pub fn save_game(&mut self, request: &Request, save: &str) -> u32 {
        let folder = Self::folder_of(request, save);
        let is_whole = !matches!(request.mode, mode::WRITE_SECURE | mode::WRITE);
        let is_secure = !matches!(request.mode, mode::MAKE | mode::WRITE);
        let old = self.about_save(request, save).map(|(sfo, _)| sfo);
        if old.as_ref().is_some_and(|sfo| sfo.is_encrypted) {
            self.message = Some(ENCRYPTED.into());
            return result::CAN_NOT_SAVE;
        }
        if old.is_none() && self.stick.is_file(&format!("{folder}/{SFO}")) {
            // It may be encrypted as well.
            self.message = Some(UNREADABLE.into());
            return result::CAN_NOT_SAVE;
        }
        let mut sfo = match old {
            Some(mut sfo) => {
                sfo.secure.retain(|name| *name != request.file);
                sfo
            }
            None => Sfo::default(),
        };
        if is_whole || sfo.directory.is_empty() {
            sfo = Sfo {
                title: self.read_text(request.at.wrapping_add(128), 128),
                name: self.read_text(request.at.wrapping_add(256), 128),
                detail: self.read_text(request.at.wrapping_add(384), 1024),
                level: self.read_word(request.at.wrapping_add(1408)) & 0xFF,
                directory: format!("{}{save}", request.game),
                ..sfo
            };
        }
        let mut files = Vec::new();
        if !request.file.is_empty() {
            files.push((request.file.clone(), self.block(request.data, request.size)));
            if is_secure {
                sfo.secure.push(request.file.clone());
            }
        }
        if is_whole {
            for (name, at) in PICTURES {
                let [data, _, size] =
                    [0, 4, 8].map(|i| self.read_word(request.at.wrapping_add(at + i)));
                if data != 0 && size != 0 {
                    files.push((name.to_owned(), self.block(data, size)));
                }
            }
        }
        files.push((SFO.to_owned(), sfo.write()));
        for (name, bytes) in &mut files {
            self.spend(bytes.len() as u32);
            *name = format!("{folder}/{name}");
        }
        if let Err(error) = self.stick.put(files, seconds(self)) {
            self.message = Some(error);
            return result::CAN_NOT_SAVE;
        }
        // All of it goes to the computer at once.
        if self.save_stick() {
            result::DONE
        } else {
            result::CAN_NOT_SAVE
        }
    }

    pub fn load_game(&mut self, request: &Request, save: &str) -> u32 {
        let is_whole = !matches!(request.mode, mode::READ_SECURE | mode::READ);
        let [broken, no_data, no_file] = if is_whole {
            [
                result::LOAD_BROKEN,
                result::LOAD_NO_DATA,
                result::LOAD_NO_FILE,
            ]
        } else {
            [
                result::READ_BROKEN,
                result::READ_NO_DATA,
                result::READ_NO_FILE,
            ]
        };
        if !self.has_save(request, save) {
            return no_data;
        }
        let folder = Self::folder_of(request, save);
        let name = format!("{folder}/{}", request.file);
        if !self.stick.is_file(&name) {
            return no_file;
        }
        if self.is_encrypted(request, save, &request.file) {
            self.message = Some(ENCRYPTED.into());
            return broken;
        }
        let Some(bytes) = self.stick.read_all(&name) else {
            return broken;
        };
        if bytes.len() > self.room(request.data, request.room) as usize {
            return broken;
        }
        self.write_bytes(request.data, &bytes);
        self.write_word(request.at.wrapping_add(124), bytes.len() as u32);
        self.spend(bytes.len() as u32);
        if is_whole {
            self.tell_about_save(request, save, &folder);
        }
        result::DONE
    }

    /// Gives the program the texts and pictures of a save, too.
    fn tell_about_save(&mut self, request: &Request, save: &str, folder: &str) {
        if let Some((sfo, _)) = self.about_save(request, save) {
            let texts = [
                (128, 128, sfo.title),
                (256, 128, sfo.name),
                (384, 1024, sfo.detail),
            ];
            for (at, room, text) in texts {
                let mut bytes = text.into_bytes();
                bytes.truncate(room - 1);
                bytes.resize(room, 0);
                self.write_bytes(request.at.wrapping_add(at), &bytes);
            }
            self.write_bytes(request.at.wrapping_add(1408), &[sfo.level as u8]);
        }
        for (name, at) in PICTURES {
            let at = request.at.wrapping_add(at);
            let (to, room) = (self.read_word(at), self.read_word(at.wrapping_add(4)));
            if to == 0 {
                continue;
            }
            if let Some(bytes) = self.stick.read_all(&format!("{folder}/{name}")) {
                let size = self.room(to, room).min(bytes.len() as u32);
                self.write_bytes(to, &bytes[..size as usize]);
                self.write_word(at.wrapping_add(8), size);
            }
        }
    }

    /// Removes a save with everything in it.
    pub fn delete_save(&mut self, request: &Request, save: &str) -> bool {
        if !self.has_save(request, save) {
            return false;
        }
        let folder = Self::folder_of(request, save);
        for entry in self.stick.list(&folder) {
            self.stick.remove(&format!("{folder}/{}", entry.name));
        }
        let is_gone = self.stick.remove_directory(&folder);
        self.save_stick() && is_gone
    }

    fn erase(&mut self, request: &Request) -> u32 {
        let save = &request.save;
        if !self.has_save(request, save) {
            return result::READ_NO_DATA;
        }
        let folder = Self::folder_of(request, save);
        if !self.stick.remove(&format!("{folder}/{}", request.file)) {
            return result::READ_NO_FILE;
        }
        if let Some((mut sfo, _)) = self.about_save(request, save) {
            // The list of files is part of what is encrypted.
            if !sfo.is_encrypted {
                sfo.secure.retain(|name| *name != request.file);
                let time = seconds(self);
                let files = vec![(format!("{folder}/{SFO}"), sfo.write())];
                if let Err(error) = self.stick.put(files, time) {
                    self.message = Some(error);
                }
            }
        }
        if self.save_stick() {
            result::DONE
        } else {
            result::CAN_NOT_SAVE
        }
    }

    // What there is, and how much room it needs.

    fn write_size(&mut self, at: u32, clusters: u32) {
        let kilobytes = clusters * KILOBYTES;
        self.write_word(at, kilobytes);
        self.write_bytes(at.wrapping_add(4), &size_text(kilobytes.into()));
    }

    /// Clusters, and the same in kilobytes, twice.
    fn write_used(&mut self, at: u32, clusters: u32) {
        self.write_word(at, clusters);
        self.write_size(at.wrapping_add(4), clusters);
        self.write_size(at.wrapping_add(16), clusters);
    }

    /// Clusters that a new save needs: for itself, its parameters, its data, and its pictures.
    fn needed(&self, request: &Request) -> u32 {
        let sizes = PICTURES.map(|(_, at)| self.read_word(request.at.wrapping_add(at + 8)));
        let sizes = sizes.into_iter().map(|size| size.div_ceil(CLUSTER));
        2 + request.size.div_ceil(CLUSTER).max(1) + sizes.sum::<u32>()
    }

    fn sizes(&mut self, request: &Request) -> u32 {
        let [free, data, need] =
            [1488, 1492, 1496].map(|at| self.read_word(request.at.wrapping_add(at)));
        if free != 0 {
            let clusters = self.free_clusters();
            self.write_word(free, CLUSTER);
            self.write_word(free.wrapping_add(4), clusters);
            self.write_size(free.wrapping_add(8), clusters);
        }
        if need != 0 {
            self.write_used(need, self.needed(request));
        }
        if data == 0 {
            return result::DONE;
        }
        let of = Request {
            game: self.read_name(data, 13),
            save: self.read_name(data.wrapping_add(16), 20),
            ..self.savedata_request()
        };
        if !self.has_save(&of, &of.save) {
            return result::SIZES_NO_DATA;
        }
        let entries = self.stick.list(&Self::folder_of(&of, &of.save));
        let clusters = entries.iter().map(|entry| entry.size.div_ceil(CLUSTER));
        self.write_used(data.wrapping_add(36), 1 + clusters.sum::<u32>());
        result::DONE
    }

    fn write_dates(&mut self, at: u32, entry: &Entry) {
        let date = date(entry.time.unwrap_or(0), 0);
        for i in 0..3 {
            self.write_bytes(at.wrapping_add(16 * i), &date);
        }
    }

    fn write_name(&mut self, at: u32, name: &str, room: usize) {
        let mut bytes = unescape(name);
        bytes.truncate(room - 1);
        bytes.resize(room, 0);
        self.write_bytes(at, &bytes);
    }

    /// The saves of the game whose names fit.
    fn list_saves(&mut self, request: &Request) -> u32 {
        let list = self.read_word(request.at.wrapping_add(1524));
        if list == 0 {
            return result::DONE;
        }
        let (most, to) = (self.read_word(list), self.read_word(list.wrapping_add(8)));
        let mut names = self.saves_of(&request.game);
        let pattern = unescape(&request.save);
        names.retain(|name| fits(&pattern, &unescape(name)));
        names.truncate(most as usize);
        self.write_word(list.wrapping_add(4), names.len() as u32);
        for (i, name) in names.iter().enumerate() {
            let at = to.wrapping_add(72 * i as u32);
            let Some(entry) = self.stick.look(&Self::folder_of(request, name)) else {
                continue;
            };
            self.write_word(at, 0x11FF);
            self.write_dates(at.wrapping_add(4), &entry);
            self.write_name(at.wrapping_add(52), name, 20);
        }
        result::DONE
    }

    /// The files of a save: with a key, without one, and those of the system.
    fn list_files(&mut self, request: &Request) -> u32 {
        let list = self.read_word(request.at.wrapping_add(1528));
        if list == 0 {
            return result::DONE;
        }
        let mut counts = [0; 3];
        let is_there = self.has_save(request, &request.save);
        if is_there {
            let about = self.about_save(request, &request.save);
            let secure = about.map_or_else(Vec::new, |(sfo, _)| sfo.secure);
            for entry in self.stick.list(&Self::folder_of(request, &request.save)) {
                let is = |name: &str| entry.name.eq_ignore_ascii_case(name);
                let kind = if is(SFO) || PICTURES.iter().any(|(name, _)| is(name)) {
                    2
                } else {
                    usize::from(!secure.iter().any(|name| is(name)))
                };
                let most = self.read_word(list.wrapping_add(4 * kind as u32));
                let to = self.read_word(list.wrapping_add(24 + 4 * kind as u32));
                if entry.is_directory || counts[kind] >= most || to == 0 {
                    continue;
                }
                let at = to.wrapping_add(80 * counts[kind]);
                counts[kind] += 1;
                self.write_word(at, 0x21FF);
                self.write_word(at.wrapping_add(4), 0);
                self.write_long(at.wrapping_add(8), entry.size.into());
                self.write_dates(at.wrapping_add(16), &entry);
                self.write_name(at.wrapping_add(64), &entry.name, 16);
            }
        }
        for (i, count) in counts.into_iter().enumerate() {
            self.write_word(list.wrapping_add(12 + 4 * i as u32), count);
        }
        if is_there {
            result::DONE
        } else {
            result::READ_NO_DATA
        }
    }

    /// How much room there is, and how much more some files would need.
    fn get_size(&mut self, request: &Request) -> u32 {
        let info = self.read_word(request.at.wrapping_add(1532));
        if info != 0 {
            let free = self.free_clusters();
            let mut needed = 0_u32;
            for i in 0..2 {
                let count = self.read_word(info.wrapping_add(4 * i)).min(99);
                let entries = self.read_word(info.wrapping_add(8 + 4 * i));
                for entry in 0..count {
                    let size = self.read_long(entries.wrapping_add(24 * entry));
                    let clusters = size.div_ceil(CLUSTER.into()).min(u32::MAX.into());
                    needed = needed.saturating_add(clusters as u32);
                }
            }
            self.write_word(info.wrapping_add(16), CLUSTER);
            self.write_word(info.wrapping_add(20), free);
            self.write_size(info.wrapping_add(24), free);
            // Nothing, as long as it fits.
            let missing = needed.saturating_sub(free).min(1 << 20);
            for at in [36, 48] {
                if missing == 0 {
                    self.write_bytes(info.wrapping_add(at), &[0; 12]);
                } else {
                    self.write_size(info.wrapping_add(at), missing);
                }
            }
        }
        if self.has_save(request, &request.save) {
            result::DONE
        } else {
            result::READ_NO_DATA
        }
    }

    /// Does what needs no answer from the player.
    pub fn do_savedata(&mut self, request: &Request) -> u32 {
        let save = &request.save;
        match request.mode {
            mode::AUTOLOAD | mode::READ_SECURE | mode::READ => self.load_game(request, save),
            mode::AUTOSAVE | mode::MAKE_SECURE | mode::MAKE | mode::WRITE_SECURE | mode::WRITE => {
                self.save_game(request, save)
            }
            mode::SIZES => self.sizes(request),
            mode::AUTODELETE if self.delete_save(request, save) => result::DONE,
            mode::AUTODELETE => result::DELETE_NO_DATA,
            mode::DELETE_DATA if self.delete_save(request, save) => result::DONE,
            mode::DELETE_DATA => result::READ_NO_DATA,
            mode::LIST => self.list_saves(request),
            mode::FILES => self.list_files(request),
            mode::ERASE_SECURE | mode::ERASE => self.erase(request),
            mode::GET_SIZE => self.get_size(request),
            _ => result::DONE,
        }
    }

    /// Tells the program which save the player has chosen.
    pub fn tell_chosen(&mut self, request: &Request, save: &str) {
        self.write_name(request.at.wrapping_add(76), save, 20);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_fit_names() {
        for (pattern, name, expected) in [
            ("DATA0", "data0", true),
            ("DATA0", "DATA01", false),
            ("DATA?", "DATA1", true),
            ("DATA?", "DATA", false),
            ("*", "", true),
            ("D*A*1", "DATA01", true),
            ("D*A*1", "DATA02", false),
            ("", "DATA", false),
        ] {
            assert_eq!(
                fits(pattern.as_bytes(), name.as_bytes()),
                expected,
                "{pattern} {name}"
            );
        }
    }

    #[test]
    fn sizes_are_short() {
        let text = |kilobytes| crate::sfo::text(&size_text(kilobytes));
        assert_eq!([96, 5000, 1 << 24].map(text), ["96 KB", "4 MB", "16 GB"]);
    }
}

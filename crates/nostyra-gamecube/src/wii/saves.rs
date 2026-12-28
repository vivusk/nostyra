//! What the console's memory keeps of a game when it is off: the folder with the title's own
//! data, in one file beside the game's states. Everything else in that memory is made anew at
//! each start.
//!
//! The file has a head, then for each file and folder a line of numbers, its path in the
//! title's folder and its bytes, and at last a sum of everything before. All numbers are
//! little-endian. A file that is not whole stays as it is, and nothing is written over it.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use nostyra_core_kit::KeptFile;

use super::es::data_folder;
use super::ios::Ios;
use super::nand::{Nand, Node, Rights};

pub const FILE: &str = "wii-saves.bin";
const MAGIC: &[u8; 12] = b"NostyraWii\0\0";
const VERSION: u32 = 1;
const HEAD_BYTES: usize = 20;
const ENTRY_BYTES: usize = 18;
const SUM_BYTES: usize = 8;
/// The length of a folder.
const FOLDER: u32 = u32::MAX;

/// Fields without a change until the file is written, and how many it takes as long as the
/// program has not closed what it writes.
const SETTLED: u32 = 60;
const LEFT_OPEN: u32 = 600;

fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |sum, &byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    })
}

fn pack(nand: &Nand, title: u64) -> Vec<u8> {
    let folder = data_folder(title) + "/";
    let mut data = MAGIC.to_vec();
    data.extend(VERSION.to_le_bytes());
    data.extend((nand.within(&folder).count() as u32).to_le_bytes());
    for (path, node) in nand.within(&folder) {
        let name = &path[folder.len()..];
        let bytes = node.data.as_deref();
        data.extend(
            bytes
                .map_or(FOLDER, |bytes| bytes.len() as u32)
                .to_le_bytes(),
        );
        data.extend(node.rights.owner.to_le_bytes());
        data.extend(node.rights.group.to_le_bytes());
        data.extend(node.rights.modes);
        data.push(node.rights.attributes);
        data.extend((name.len() as u32).to_le_bytes());
        data.extend(name.as_bytes());
        data.extend(bytes.unwrap_or_default());
    }
    data.extend(sum(&data).to_le_bytes());
    data
}

/// The paths and what is there. `None` if the file is damaged or from a later version.
fn unpack(data: &[u8]) -> Option<Vec<(&str, Node)>> {
    let (rest, end) = data.split_last_chunk::<SUM_BYTES>()?;
    let (head, mut rest) = rest.split_first_chunk::<HEAD_BYTES>()?;
    let number = |bytes: &[u8]| Some(u32::from_le_bytes(*bytes.first_chunk()?));
    let is_whole = u64::from_le_bytes(*end) == sum(&data[..data.len() - SUM_BYTES]);
    if !is_whole || !head.starts_with(MAGIC) || number(&head[12..])? != VERSION {
        return None;
    }
    let mut found = Vec::new();
    for _ in 0..number(&head[16..])? {
        let (entry, after) = rest.split_first_chunk::<ENTRY_BYTES>()?;
        let bytes = number(entry)?;
        let rights = Rights {
            owner: number(&entry[4..])?,
            group: u16::from_le_bytes([entry[8], entry[9]]),
            modes: [entry[10], entry[11], entry[12]],
            attributes: entry[13],
        };
        let (name, after) = after.split_at_checked(number(&entry[14..])? as usize)?;
        let count = if bytes == FOLDER { 0 } else { bytes as usize };
        let (content, after) = after.split_at_checked(count)?;
        let data = (bytes != FOLDER).then(|| content.to_vec());
        found.push((std::str::from_utf8(name).ok()?, Node { rights, data }));
        rest = after;
    }
    rest.is_empty().then_some(found)
}

/// Puts what a file holds in the place of what the title has. `false` if that cannot be; then
/// nothing has changed.
fn put_back(ios: &mut Ios, data: &[u8]) -> bool {
    let Some(entries) = unpack(data) else {
        return false;
    };
    let folder = data_folder(ios.title);
    // Tried without the rest of the memory, which always has room.
    let mut nand = Nand::default();
    let done = entries.iter().try_for_each(|(name, node)| {
        let path = format!("{folder}/{name}");
        match &node.data {
            Some(data) => nand.put(&path, node.rights, data),
            None => {
                nand.make_all(&path);
                nand.set_rights(&path, node.rights)
            }
        }
    });
    done.is_ok() && ios.nand.take_over(&folder, nand)
}

/// The way from the console's memory to the file and back.
#[derive(Default)]
pub struct Saves {
    /// `None`: there is nowhere to write to, or the file there must stay as it is.
    path: Option<PathBuf>,
    /// What the file holds, or a page has got.
    written: Vec<u8>,
    /// The memory's count of changes at the last look, and fields since it was another.
    seen: u32,
    quiet: u32,
    /// The file has everything of that count.
    settled: bool,
    /// What [`Saves::show`] gave out.
    shown: Vec<u8>,
    /// For a page: how often the file has changed, and when.
    version: u32,
    time: u64,
}

impl Saves {
    /// Uses a folder from now on. The text is something to show.
    pub fn attach(&mut self, ios: &mut Ios, folder: &Path) -> Option<String> {
        let path = folder.join(FILE);
        let message = match std::fs::read(&path) {
            Ok(data) if put_back(ios, &data) => {
                self.path = Some(path);
                self.written = data;
                None
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                self.path = Some(path);
                let count = add_saves_of_dolphin(ios, folder);
                (count != 0).then(|| format!("Saves copied from Dolphin: {count}"))
            }
            // Never write over something that was not understood.
            _ => Some(format!(
                "{FILE} cannot be read. It stays as it is; nothing new is saved there."
            )),
        };
        self.start(ios);
        message
    }

    /// What a page has kept.
    pub fn take_in(&mut self, ios: &mut Ios, files: &[KeptFile<'_>]) -> Result<(), String> {
        if let Some(file) = files.iter().find(|file| file.path == FILE) {
            if !put_back(ios, file.bytes) {
                return Err(format!("{FILE} is damaged."));
            }
            self.written = file.bytes.to_vec();
            self.time = file.time;
        }
        self.start(ios);
        Ok(())
    }

    fn start(&mut self, ios: &Ios) {
        if self.written.is_empty() {
            self.written = pack(&Nand::default(), ios.title);
        }
        self.seen = ios.nand.changes();
        // What was copied from elsewhere has to be written soon.
        self.quiet = 0;
        self.settled = false;
    }

    fn look(&mut self, ios: &Ios) {
        if self.seen != ios.nand.changes() {
            self.seen = ios.nand.changes();
            self.quiet = 0;
            self.settled = false;
        }
    }

    /// Writes changes once the program is done with them. The text is a problem to show.
    pub fn field_passed(&mut self, ios: &Ios) -> Option<String> {
        self.look(ios);
        self.quiet = self.quiet.saturating_add(1);
        let is_due = match self.quiet {
            LEFT_OPEN => true,
            // Again if it was open the first time.
            SETTLED..LEFT_OPEN => self.quiet.is_multiple_of(SETTLED) && !ios.writes(),
            _ => false,
        };
        is_due.then(|| self.write(ios)).flatten()
    }

    /// The console is switched off. Something that is only half written is not kept: the file
    /// has what was there before.
    pub fn finish(&mut self, ios: &Ios) -> Option<String> {
        let is_whole = !ios.writes() || self.quiet >= LEFT_OPEN;
        is_whole.then(|| self.write(ios)).flatten()
    }

    /// The same with another console after it, which finds what the file has.
    pub fn restart(&mut self, old: &Ios, new: &mut Ios) -> Option<String> {
        let mut problem = self.finish(old);
        // With a file that must stay as it is, too, a game keeps its saves until the end.
        let data = if problem.is_none() && !old.writes() {
            pack(&old.nand, old.title)
        } else {
            self.written.clone()
        };
        if !put_back(new, &data) {
            problem = problem.or(Some("The saves could not be taken along.".into()));
        }
        self.start(new);
        problem
    }

    /// The file's name; `None` if there is nowhere to write to, or the file must stay as it is.
    pub fn file_name(&self) -> Option<&'static str> {
        self.path.is_some().then_some(FILE)
    }

    /// What the file holds once it is up to date. As long as the program writes, that is what
    /// it has now. It stays where it is until something changes.
    pub fn show(&mut self, ios: &Ios) -> &mut [u8] {
        let data = if ios.writes() {
            self.written.clone()
        } else {
            pack(&ios.nand, ios.title)
        };
        if self.shown != data {
            self.shown = data;
        }
        &mut self.shown
    }

    fn write(&mut self, ios: &Ios) -> Option<String> {
        self.look(ios);
        if self.settled {
            return None;
        }
        let data = pack(&ios.nand, ios.title);
        if data == self.written {
            self.settled = true;
            return None;
        }
        if let Some(path) = &self.path {
            if let Err(error) = write_file(path, &data) {
                return Some(format!("The save could not be written: {error}"));
            }
        }
        self.settled = true;
        self.written = data;
        self.version = self.version.wrapping_add(1);
        let now = nostyra_core_kit::utc_time().unwrap_or_default();
        self.time = now.max(0) as u64;
        None
    }

    /// For a page, which has no folder.
    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn kept_files(&self) -> Vec<KeptFile<'_>> {
        let is_there =
            self.path.is_none() && unpack(&self.written).is_some_and(|it| !it.is_empty());
        let file = KeptFile {
            path: FILE,
            time: self.time,
            bytes: &self.written,
        };
        is_there.then_some(file).into_iter().collect()
    }
}

/// In two steps, so that there is a whole file at any time.
fn write_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut new = path.to_owned().into_os_string();
    new.push(".tmp");
    {
        let mut file = std::fs::File::create(&new)?;
        file.write_all(data)?;
        file.sync_all()?;
    }
    std::fs::rename(&new, path)
}

/// Takes the title's files that Dolphin has in the game's folder. They stay there as they are.
fn add_saves_of_dolphin(ios: &mut Ios, folder: &Path) -> usize {
    let to = data_folder(ios.title);
    let from = folder.join("User/Wii").join(&to[1..]);
    let mut folders = vec![(from, to)];
    let mut count = 0;
    while let Some((from, to)) = folders.pop() {
        let entries = std::fs::read_dir(from).into_iter().flatten().flatten();
        for entry in entries {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let place = format!("{to}/{name}");
            // Links are neither.
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push((entry.path(), place)),
                Ok(kind) if kind.is_file() => {
                    let data = std::fs::read(entry.path());
                    let done =
                        data.is_ok_and(|data| ios.nand.put(&place, Rights::ALL, &data).is_ok());
                    count += usize::from(done);
                }
                _ => {}
            }
        }
    }
    count
}

#[cfg(test)]
#[path = "saves_tests.rs"]
mod tests;

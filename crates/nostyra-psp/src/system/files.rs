//! Files on the disc and on the memory stick.

use super::dates::date;
use super::threads::result;
use super::utility::seconds;
use super::{errors, object, own, text, text_of, wait, Handle, Wait, HANDLES};
use crate::clock::{MICROSECOND, NEVER};
use crate::console::Console;
use crate::cpu::reg;
use crate::disc::{Entry, SECTOR};
use crate::names::{is_path, unescape};

/// Kinds of handles.
pub mod kind {
    pub const DISC_FILE: u8 = 1;
    /// The disc as a whole. Places and sizes count sectors.
    pub const DISC: u8 = 2;
    pub const DISC_DIRECTORY: u8 = 3;
    pub const STICK_FILE: u8 = 4;
    pub const STICK_DIRECTORY: u8 = 5;
    pub const TERMINAL: u8 = 6;
    /// A file that was open for writing when the state was saved.
    pub const LOST: u8 = 7;
}

/// The first number that programs get for a file. Those before are the terminal's.
const FIRST: u32 = 3;

/// How long the drive takes: for every access, and for so many bytes at a time.
fn duration(bytes: u32) -> u64 {
    (100 + u64::from(bytes) / 8) * MICROSECOND
}

/// The same for the memory stick, as measured in PPSSPP.
fn stick_duration(bytes: u32) -> u64 {
    (100 + u64::from(bytes) / 100) * MICROSECOND
}

/// Bits of the flags for opening a file.
mod flag {
    pub const READS: u32 = 1;
    pub const WRITES: u32 = 2;
    pub const APPENDS: u32 = 0x100;
    pub const CREATES: u32 = 0x200;
    pub const CLEARS: u32 = 0x400;
    /// Only if there is none yet.
    pub const IS_NEW: u32 = 0x800;
}

impl Handle {
    fn is_directory(&self) -> bool {
        matches!(self.kind, kind::DISC_DIRECTORY | kind::STICK_DIRECTORY)
    }

    fn duration(&self, bytes: u32) -> u64 {
        if self.kind == kind::STICK_FILE {
            stick_duration(bytes)
        } else {
            duration(bytes)
        }
    }

    fn is_writer(&self) -> bool {
        self.is_used && self.kind == kind::STICK_FILE && self.flags & flag::WRITES != 0
    }
}

/// Files that were being written cannot go on. Programs get errors for them, so that they do
/// not take them for complete.
pub fn lose_writers(handles: &mut [Handle]) {
    for handle in handles.iter_mut().filter(|handle| handle.is_writer()) {
        handle.kind = kind::LOST;
    }
}

/// Where a path leads.
enum Place {
    /// With the parts of the path.
    Disc(Vec<String>),
    /// A piece of the disc by its sector and size.
    Sectors(u32, u32),
    WholeDisc,
    Stick(String),
    Nowhere,
}

fn place(path: &str) -> Place {
    let (device, rest) = path.split_once(':').unwrap_or(("disc0", path));
    let device = device.to_ascii_lowercase();
    let parts = || {
        let mut parts: Vec<String> = Vec::new();
        for part in rest.split(['/', '\\']) {
            match part {
                "" | "." => {}
                // There is nothing above the first directory.
                ".." => {
                    parts.pop();
                }
                _ => parts.push(part.to_owned()),
            }
        }
        parts
    };
    match device.as_str() {
        "disc0" | "umd0" | "umd1" | "umd" | "isofs" => {
            let number = |key: &str| {
                let at = rest.find(key)? + key.len();
                let digits = rest[at..].trim_start_matches("0x");
                let end = digits.find(|c: char| !c.is_ascii_hexdigit());
                u32::from_str_radix(&digits[..end.unwrap_or(digits.len())], 16).ok()
            };
            if let (Some(sector), Some(size)) = (number("sce_lbn"), number("_size")) {
                return Place::Sectors(sector, size);
            }
            let as_text = |part: String| String::from_utf8_lossy(&unescape(&part)).into_owned();
            let parts: Vec<String> = parts().into_iter().map(as_text).collect();
            if parts.is_empty() && device.starts_with("umd") && !rest.contains('/') {
                Place::WholeDisc
            } else {
                Place::Disc(parts)
            }
        }
        "ms0" | "fatms0" | "fatms" | "ms" => Place::Stick(parts().join("/")),
        _ => Place::Nowhere,
    }
}

/// Of the memory stick that programs see: 1 GiB, by clusters of 32 KiB.
pub const CLUSTER: u32 = 0x8000;
const CLUSTERS: u32 = 0x8000;

impl Console {
    pub fn free_clusters(&self) -> u32 {
        let used = self.stick.used(CLUSTER.into()) / u64::from(CLUSTER);
        CLUSTERS.saturating_sub(used as u32)
    }

    fn handle(&mut self, number: u32) -> Result<&mut Handle, u32> {
        self.kernel
            .handles
            .get_mut(number as usize)
            .filter(|handle| handle.is_used && handle.kind != kind::LOST)
            .ok_or(errors::BAD_FILE)
    }

    fn directory(&mut self, number: u32) -> Result<&mut Handle, u32> {
        let handle = self.handle(number)?;
        if handle.is_directory() {
            Ok(handle)
        } else {
            Err(errors::BAD_FILE)
        }
    }

    /// A file with nothing on its way.
    fn free_file(&mut self, number: u32) -> Result<&mut Handle, u32> {
        let handle = self.handle(number)?;
        match (handle.is_directory(), handle.has_result) {
            (true, _) => Err(errors::BAD_FILE),
            (_, true) => Err(errors::ASYNC_BUSY),
            _ => Ok(handle),
        }
    }

    /// Closes a file or a directory. One that is lost goes, too, but the program gets an error.
    fn take_handle(&mut self, number: u32, is_directory: bool) -> Result<Handle, u32> {
        if let Ok(handle) = self.handle(number) {
            if handle.is_directory() != is_directory {
                return Err(errors::BAD_FILE);
            }
            return Ok(std::mem::take(handle));
        }
        if let Some(handle) = self.kernel.handles.get_mut(number as usize) {
            *handle = Handle::default();
        }
        Err(errors::BAD_FILE)
    }

    fn add_handle(&mut self, handle: Handle) -> u32 {
        let mut free = FIRST as usize..HANDLES;
        match free.find(|&i| !self.kernel.handles[i].is_used) {
            Some(number) => {
                self.kernel.handles[number] = Handle {
                    is_used: true,
                    busy_until: NEVER,
                    ..handle
                };
                number as u32
            }
            None => errors::TOO_MANY_FILES,
        }
    }

    fn open_file(&mut self, path: &str, flags: u32) -> u32 {
        match place(path) {
            Place::Disc(parts) => match self.find_on_disc(&parts) {
                Some(entry) if !entry.is_directory => self.add_handle(Handle {
                    kind: kind::DISC_FILE,
                    place: entry.sector,
                    size: entry.size,
                    ..Handle::default()
                }),
                _ => errors::NOT_FOUND,
            },
            Place::Sectors(place, size) => self.add_handle(Handle {
                kind: kind::DISC_FILE,
                place,
                size,
                ..Handle::default()
            }),
            Place::WholeDisc => {
                let size = self.disc.as_ref().map_or(0, |disc| disc.sectors());
                self.add_handle(Handle {
                    kind: kind::DISC,
                    size,
                    ..Handle::default()
                })
            }
            Place::Stick(name) => self.open_on_stick(&name, flags),
            Place::Nowhere => errors::NO_DEVICE,
        }
    }

    fn open_on_stick(&mut self, name: &str, flags: u32) -> u32 {
        let Some(path) = text(name).filter(|_| is_path(name)) else {
            return errors::NOT_FOUND;
        };
        if flags == 0 {
            return errors::BAD_ARGUMENT;
        }
        if self.stick.is_directory(name) {
            return errors::NOT_FOUND;
        }
        let has = |flag: u32| flags & flag != 0;
        let is_there = self.stick.is_file(name);
        if is_there && has(flag::CREATES) && has(flag::IS_NEW) {
            return errors::FILE_EXISTS;
        }
        if !is_there && !has(flag::CREATES) {
            return errors::NOT_FOUND;
        }
        let number = self.add_handle(Handle {
            kind: kind::STICK_FILE,
            flags,
            name: path,
            ..Handle::default()
        });
        // Nothing has happened to the file until here.
        let Some(place) = self
            .kernel
            .handles
            .get(number as usize)
            .map(|_| number as usize)
        else {
            return number;
        };
        if !is_there || (has(flag::WRITES) && has(flag::CLEARS)) {
            if let Err(error) = self.stick.begin(name, seconds(self)) {
                self.kernel.handles[place] = Handle::default();
                self.message = Some(error);
                return errors::NO_SPACE;
            }
        }
        if has(flag::APPENDS) {
            self.kernel.handles[place].at = self.stick.size(name);
        }
        if !is_there && !has(flag::WRITES) {
            // Nobody will write to it, so it is complete.
            self.stick.commit(name);
            self.save_stick();
        }
        number
    }

    /// Whether a program has this file of the memory stick open.
    fn is_open(&self, name: &str) -> bool {
        let mut handles = self.kernel.handles.iter();
        handles.any(|handle| {
            handle.is_used
                && handle.kind == kind::STICK_FILE
                && text_of(&handle.name).eq_ignore_ascii_case(name)
        })
    }

    /// A program has closed a file. If nobody else writes to it, what is written takes the
    /// place of what was there.
    fn complete(&mut self, handle: &Handle) -> u32 {
        if !handle.is_writer() {
            return 0;
        }
        let name = text_of(&handle.name);
        let is_same =
            |other: &Handle| other.is_writer() && text_of(&other.name).eq_ignore_ascii_case(&name);
        let mut others = self.kernel.handles.iter().filter(|other| !other.is_left);
        if others.any(is_same) {
            return 0;
        }
        if !self.stick.commit(&name) {
            return errors::NO_SPACE;
        }
        self.saved()
    }

    /// Brings the memory stick to the computer. Whether that has worked.
    pub fn save_stick(&mut self) -> bool {
        let done = self.stick.flush();
        let is_done = done.is_ok();
        if let Some(text) = done.err().or(self.stick.notice.take()) {
            self.message = Some(text);
        }
        is_done
    }

    /// The same as a result for programs.
    fn saved(&mut self) -> u32 {
        if self.save_stick() {
            0
        } else {
            errors::NO_SPACE
        }
    }

    fn find_on_disc(&mut self, parts: &[String]) -> Option<Entry> {
        self.disc.as_mut()?.find(parts)
    }

    /// Reads into the program's memory. Gives what the function returns, and how many bytes
    /// it were.
    fn read_file(&mut self, number: u32, to: u32, size: u32) -> (u32, u32) {
        let handle = match self.free_file(number) {
            Ok(handle) => *handle,
            Err(error) => return (error, 0),
        };
        let access = handle.flags & (flag::READS | flag::WRITES);
        if handle.kind == kind::STICK_FILE && access == flag::WRITES {
            return (errors::BAD_FILE, 0);
        }
        if let Err(error) = check_place(to, size) {
            return (error, 0);
        }
        // No more than what fits there.
        let room = self.room(to, u32::MAX);
        let size = size.min(match handle.kind {
            kind::DISC => room / SECTOR as u32,
            _ => room,
        });
        let left = handle.size.saturating_sub(handle.at).min(size);
        let (bytes, count) = match handle.kind {
            kind::DISC_FILE | kind::DISC => {
                let (sector, skip, bytes) = if handle.kind == kind::DISC {
                    (handle.at, 0, left.saturating_mul(SECTOR as u32))
                } else {
                    let at = handle.at / SECTOR as u32;
                    (
                        handle.place.saturating_add(at),
                        handle.at % SECTOR as u32,
                        left,
                    )
                };
                let data = match &mut self.disc {
                    Some(disc) => disc.read(sector, skip as usize, bytes as usize),
                    None => Err("There is no disc.".to_owned()),
                };
                match data {
                    Ok(data) => (data, left),
                    Err(error) => {
                        self.message = Some(error);
                        return (errors::BAD_FILE, 0);
                    }
                }
            }
            kind::STICK_FILE => {
                let name = text_of(&handle.name);
                let Some(data) = self.stick.read(&name, handle.at, size) else {
                    return (errors::BAD_FILE, 0);
                };
                let count = data.len() as u32;
                (data, count)
            }
            _ => return (0, 0),
        };
        self.write_bytes(to, &bytes);
        if let Ok(handle) = self.handle(number) {
            handle.at = handle.at.saturating_add(count);
        }
        (count, bytes.len() as u32)
    }

    fn write_file(&mut self, number: u32, from: u32, size: u32) -> u32 {
        if number == 1 || number == 2 {
            let text = self.read_bytes(from, size.min(4096) as usize);
            self.say(&String::from_utf8_lossy(&text));
            return size;
        }
        let handle = match self.free_file(number) {
            Ok(handle) => *handle,
            Err(error) => return error,
        };
        if handle.kind != kind::STICK_FILE || handle.flags & flag::WRITES == 0 {
            return errors::BAD_FILE;
        }
        if let Err(error) = check_place(from, size) {
            return error;
        }
        let size = self.room(from, size);
        let bytes = self.read_bytes(from, size as usize);
        let (name, time) = (text_of(&handle.name), seconds(self));
        if !self.stick.write(&name, handle.at, &bytes, time) {
            return errors::NO_SPACE;
        }
        self.spend(size);
        if let Ok(handle) = self.handle(number) {
            handle.at = handle.at.saturating_add(size);
            handle.is_left = false;
        }
        size
    }

    fn seek(&mut self, number: u32, offset: i64, whence: u32) -> Result<u64, u32> {
        let mut handle = *self.free_file(number)?;
        if handle.kind == kind::STICK_FILE {
            handle.size = self.stick.size(&text_of(&handle.name));
        }
        let from = match whence {
            0 => 0,
            1 => i64::from(handle.at),
            2 => i64::from(handle.size),
            _ => return Err(errors::BAD_WHENCE),
        };
        let at = from.saturating_add(offset);
        if !(0..=i64::from(u32::MAX)).contains(&at) {
            return Err(errors::BAD_ARGUMENT);
        }
        self.handle(number)?.at = at as u32;
        Ok(at as u64)
    }

    /// Notes what something in the background will give, and when.
    fn later(&mut self, number: u32, result: u64, bytes: u32) -> u32 {
        self.tell_in_time();
        let clock = self.clock;
        match self.handle(number) {
            Ok(handle) => {
                handle.busy_until = clock + handle.duration(bytes);
                handle.result = result;
                handle.has_result = true;
                if handle.callback != 0 {
                    handle.tells_at = handle.busy_until;
                    let first = handle.tells_at.min(self.kernel.files_tell_at);
                    self.kernel.files_tell_at = first;
                }
                0
            }
            Err(error) => error,
        }
    }

    /// While interrupts are off, a callback may not have heard yet of what is finished.
    fn tell_in_time(&mut self) {
        if self.kernel.files_tell_at <= self.clock {
            self.tell_of_files();
        }
    }

    /// Tells the callbacks of files that are finished with something.
    pub fn tell_of_files(&mut self) {
        self.kernel.files_tell_at = NEVER;
        for number in 0..HANDLES {
            let handle = &mut self.kernel.handles[number];
            if handle.tells_at > self.clock {
                let first = handle.tells_at.min(self.kernel.files_tell_at);
                self.kernel.files_tell_at = first;
            } else if std::mem::take(&mut handle.tells_at) != 0 {
                let (callback, argument) = (handle.callback, handle.argument);
                self.notify(callback, argument);
            }
        }
    }

    fn write_stat(&mut self, to: u32, entry: &Entry) {
        self.fill(to, 88, 0);
        let (mode, attributes) = if entry.is_directory {
            (0x116D, 0x10)
        } else {
            (0x216D, 0x20)
        };
        self.write_word(to, mode);
        self.write_word(to.wrapping_add(4), attributes);
        self.write_long(to.wrapping_add(8), entry.size.into());
        // Three dates, on discs 2005-01-01.
        let date = date(entry.time.unwrap_or(1_104_537_600), 0);
        for i in 0..3 {
            self.write_bytes(to.wrapping_add(16 + 16 * i), &date);
        }
        self.write_word(to.wrapping_add(64), entry.sector);
    }

    pub fn look(&mut self, path: &str) -> Option<Entry> {
        match place(path) {
            Place::Disc(parts) => self.find_on_disc(&parts),
            Place::Sectors(sector, size) => Some(Entry {
                name: String::new(),
                sector,
                size,
                ..Entry::default()
            }),
            Place::Stick(name) => self.stick.look(&name),
            _ => None,
        }
    }

    /// The path that a program gives, from its device on.
    pub fn path(&self, address: u32) -> String {
        let path = self.read_name(address, 1024);
        if path.contains(':') {
            return path;
        }
        let folder = text_of(&self.kernel.folder);
        let device = folder.split(':').next().unwrap_or("");
        if path.starts_with(['/', '\\']) {
            format!("{device}:{path}")
        } else {
            format!("{folder}/{path}")
        }
    }
}

/// Where the bytes of a program are to go or come from.
fn check_place(address: u32, size: u32) -> Result<(), u32> {
    if (size as i32) < 0 {
        Err(errors::ILLEGAL_RANGE)
    } else if address == 0 && size > 0 {
        Err(errors::BAD_ARGUMENT)
    } else {
        Ok(())
    }
}

/// A 64-bit number as the result.
pub fn long(c: &mut Console, value: u64) -> u32 {
    c.cpu.r[reg::V1] = (value >> 32) as u32;
    value as u32
}

/// Errors have a sign, which fills the upper half.
fn wide(result: u32) -> u64 {
    i64::from(result as i32) as u64
}

pub fn open(c: &mut Console) -> u32 {
    let path = c.path(c.a(0));
    let number = c.open_file(&path, c.a(1));
    c.delay(duration(0), number)
}

pub fn open_async(c: &mut Console) -> u32 {
    let path = c.path(c.a(0));
    let number = c.open_file(&path, c.a(1));
    if number as i32 >= 0 {
        c.later(number, number.into(), 0);
        return number;
    }
    // The error comes when the program asks for the result.
    let handle = c.add_handle(Handle {
        kind: kind::TERMINAL,
        closes: true,
        ..Handle::default()
    });
    c.later(handle, wide(number), 0);
    handle
}

pub fn close(c: &mut Console) -> u32 {
    if c.a(0) < FIRST {
        return errors::NOT_CLOSED;
    }
    // Of something that is not finished, nobody hears any more. PPSSPP does the same.
    c.tell_in_time();
    match c.take_handle(c.a(0), false) {
        Ok(handle) => c.complete(&handle),
        Err(error) => error,
    }
}

pub fn close_directory(c: &mut Console) -> u32 {
    result(c.take_handle(c.a(0), true).map(|_| 0))
}

/// What a function in the background says at once.
fn begin(c: &mut Console, run: fn(&mut Console, u32) -> (u64, u32)) -> u32 {
    let number = c.a(0);
    if let Err(error) = c.free_file(number) {
        return error;
    }
    let (result, bytes) = run(c, number);
    c.later(number, result, bytes)
}

pub fn close_async(c: &mut Console) -> u32 {
    let number = c.a(0);
    let handle = match c.free_file(number) {
        Ok(handle) => handle,
        Err(errors::ASYNC_BUSY) => {
            // It stays open, but the program may never come back, and what it has written is
            // there.
            if let Ok(handle) = c.handle(number) {
                handle.is_left = true;
                let handle = *handle;
                c.complete(&handle);
            }
            return errors::ASYNC_BUSY;
        }
        // It may be lost, and then it goes.
        Err(_) => return result(c.take_handle(number, false).map(|_| 0)),
    };
    let old = *handle;
    // Not every program asks for the result, but the file is complete now.
    handle.closes = true;
    handle.flags &= !flag::WRITES;
    let result = c.complete(&old);
    c.later(number, wide(result), 0)
}

pub fn read(c: &mut Console) -> u32 {
    let (result, bytes) = c.read_file(c.a(0), c.a(1), c.a(2));
    if result as i32 > 0 {
        let time = c.handle(c.a(0)).map_or(0, |handle| handle.duration(bytes));
        c.delay(time, result);
    }
    result
}

pub fn read_async(c: &mut Console) -> u32 {
    begin(c, |c, number| {
        let (result, bytes) = c.read_file(number, c.a(1), c.a(2));
        (wide(result), bytes)
    })
}

pub fn write(c: &mut Console) -> u32 {
    let number = c.a(0);
    let before = c.clock;
    let result = c.write_file(number, c.a(1), c.a(2));
    if result as i32 > 0 && number >= FIRST {
        let spent = c.clock - before;
        c.delay(stick_duration(result).saturating_sub(spent), result);
    }
    result
}

pub fn write_async(c: &mut Console) -> u32 {
    begin(c, |c, number| {
        let result = c.write_file(number, c.a(1), c.a(2));
        (wide(result), if result as i32 > 0 { result } else { 0 })
    })
}

/// The offset has 64 bits, so it is in the third and fourth register.
fn far(c: &Console) -> i64 {
    (u64::from(c.a(2)) | u64::from(c.a(3)) << 32) as i64
}

pub fn seek(c: &mut Console) -> u32 {
    match c.seek(c.a(0), far(c), c.a(4)) {
        Ok(at) => long(c, at),
        Err(error) => long(c, wide(error)),
    }
}

pub fn seek_async(c: &mut Console) -> u32 {
    begin(c, |c, number| {
        let result = c.seek(number, far(c), c.a(4));
        (result.unwrap_or_else(wide), 0)
    })
}

pub fn seek_short(c: &mut Console) -> u32 {
    let offset = i64::from(c.a(1) as i32);
    match c.seek(c.a(0), offset, c.a(2)) {
        Ok(at) => at as u32,
        Err(error) => error,
    }
}

pub fn seek_short_async(c: &mut Console) -> u32 {
    begin(c, |c, number| {
        let offset = i64::from(c.a(1) as i32);
        let result = c.seek(number, offset, c.a(2));
        (result.unwrap_or_else(wide), 0)
    })
}

/// Gives the result of what was done in the background.
fn fetch(c: &mut Console, number: u32, to: u32) -> u32 {
    let handle = match c.handle(number) {
        Ok(handle) => handle,
        Err(error) => return error,
    };
    if !handle.has_result {
        return errors::NO_ASYNC;
    }
    let value = handle.result;
    handle.has_result = false;
    handle.busy_until = NEVER;
    if handle.closes {
        let old = std::mem::take(handle);
        // The file is gone before its time has come.
        if old.tells_at != 0 {
            c.notify(old.callback, old.argument);
        }
    }
    if to != 0 {
        c.write_long(to, value);
    }
    0
}

pub fn wait_async(c: &mut Console) -> u32 {
    let (number, to) = (c.a(0), c.a(1));
    let clock = c.clock;
    let until = match c.handle(number) {
        Ok(handle) if handle.has_result => handle.busy_until,
        Ok(_) => return errors::NO_ASYNC,
        Err(error) => return error,
    };
    let result = fetch(c, number, to);
    if until > clock {
        let with_callbacks = c.with_callbacks;
        // It runs its callback before it goes on.
        let handle = &mut c.kernel.handles[number as usize];
        if with_callbacks && handle.tells_at != 0 {
            handle.tells_at = clock;
            c.tell_of_files();
        }
        c.sleep(Wait {
            kind: wait::FILE,
            object: number,
            deadline: until,
            late: result,
            with_callbacks,
            ..Wait::default()
        });
    }
    result
}

pub fn poll_async(c: &mut Console) -> u32 {
    let (number, to) = (c.a(0), c.a(1));
    let clock = c.clock;
    match c.handle(number) {
        Ok(handle) if handle.has_result && handle.busy_until > clock => 1,
        Ok(_) => fetch(c, number, to),
        Err(error) => error,
    }
}

/// Which callback hears when something in the background is finished. What is finished already
/// is not told any more. All as PPSSPP does it with a program of our own.
pub fn set_async_callback(c: &mut Console) -> u32 {
    let (number, callback, argument) = (c.a(0), c.a(1), c.a(2));
    if let Err(error) = c.handle(number) {
        return error;
    }
    if c.kernel.object(object::CALLBACK, callback).is_none() {
        return errors::ILLEGAL_ARGUMENT;
    }
    c.tell_in_time();
    let clock = c.clock;
    let handle = &mut c.kernel.handles[number as usize];
    (handle.callback, handle.argument) = (callback, argument);
    if handle.has_result && handle.busy_until > clock {
        handle.tells_at = handle.busy_until;
        c.kernel.files_tell_at = c.kernel.files_tell_at.min(handle.tells_at);
    }
    0
}

pub fn stat_async(c: &mut Console) -> u32 {
    if c.a(1) == 0 {
        c.cpu.r[reg::A0 + 1] = c.a(2);
        wait_async(c)
    } else {
        c.cpu.r[reg::A0 + 1] = c.a(2);
        poll_async(c)
    }
}

pub fn stat(c: &mut Console) -> u32 {
    let path = c.path(c.a(0));
    let to = c.a(1);
    match c.look(&path) {
        Some(entry) => {
            c.write_stat(to, &entry);
            0
        }
        None => errors::NOT_FOUND,
    }
}

pub fn open_directory(c: &mut Console) -> u32 {
    let path = c.path(c.a(0));
    let Some(entry) = c.look(&path).filter(|entry| entry.is_directory) else {
        return errors::NOT_FOUND;
    };
    let (kind, name) = match place(&path) {
        Place::Stick(name) => (kind::STICK_DIRECTORY, text(&name)),
        _ => (kind::DISC_DIRECTORY, None),
    };
    c.add_handle(Handle {
        kind,
        name: name.unwrap_or([0; 128]),
        place: entry.sector,
        size: entry.size,
        ..Handle::default()
    })
}

pub fn read_directory(c: &mut Console) -> u32 {
    let (number, to) = (c.a(0), c.a(1));
    let handle = match c.directory(number) {
        Ok(handle) => {
            handle.at = handle.at.saturating_add(1);
            *handle
        }
        Err(error) => return error,
    };
    let index = handle.at as usize - 1;
    let is_on_stick = handle.kind == kind::STICK_DIRECTORY;
    let entry = if is_on_stick {
        let list = c.stick.list(&text_of(&handle.name));
        list.into_iter().nth(index)
    } else {
        let disc = c.disc.as_mut();
        disc.and_then(|disc| disc.list(handle.place, handle.size).into_iter().nth(index))
    };
    let Some(entry) = entry else {
        return c.delay(duration(0), 0);
    };
    c.write_stat(to, &entry);
    let mut name = [0; 256];
    let bytes = if is_on_stick {
        unescape(&entry.name)
    } else {
        entry.name.into_bytes()
    };
    let count = bytes.len().min(255);
    name[..count].copy_from_slice(&bytes[..count]);
    c.write_bytes(to.wrapping_add(88), &name);
    c.delay(duration(0), 1)
}

pub fn make_directory(c: &mut Console) -> u32 {
    match place(&c.path(c.a(0))) {
        Place::Stick(name) if c.stick.look(&name).is_some() => errors::FILE_EXISTS,
        Place::Stick(name) if is_path(&name) => {
            if let Err(error) = c.stick.make_directory(&name, seconds(c)) {
                c.message = Some(error);
                return errors::NO_SPACE;
            }
            c.saved()
        }
        _ => errors::NOT_FOUND,
    }
}

pub fn remove_directory(c: &mut Console) -> u32 {
    match place(&c.path(c.a(0))) {
        Place::Stick(name) if c.stick.is_file(&name) => errors::NO_ACCESS,
        Place::Stick(name) if c.stick.remove_directory(&name) => c.saved(),
        _ => errors::NOT_FOUND,
    }
}

pub fn change_folder(c: &mut Console) -> u32 {
    let path = c.path(c.a(0));
    let is_there = c.look(&path).is_some_and(|entry| entry.is_directory);
    match text(path.trim_end_matches('/')).filter(|_| is_there) {
        Some(folder) => {
            c.kernel.folder = folder;
            0
        }
        None => errors::NOT_FOUND,
    }
}

pub fn remove(c: &mut Console) -> u32 {
    match place(&c.path(c.a(0))) {
        Place::Stick(name) if c.stick.is_directory(&name) || c.is_open(&name) => errors::NO_ACCESS,
        Place::Stick(name) if c.stick.remove(&name) => c.saved(),
        _ => errors::NOT_FOUND,
    }
}

pub fn rename(c: &mut Console) -> u32 {
    let (from, time) = (c.path(c.a(0)), seconds(c));
    let to = c.read_name(c.a(1), 1024);
    let to = if to.contains([':', '/', '\\']) {
        c.path(c.a(1))
    } else {
        // A name alone stays in the same directory.
        let folder = from.rfind(['/', '\\', ':']).map_or(0, |at| at + 1);
        format!("{}{to}", &from[..folder])
    };
    match (place(&from), place(&to)) {
        (Place::Stick(from), Place::Stick(to))
            if [&from, &to].iter().all(|name| c.stick.look(name).is_some()) =>
        {
            errors::FILE_EXISTS
        }
        (Place::Stick(from), Place::Stick(to)) if c.stick.rename(&from, &to, time) => c.saved(),
        _ => errors::NOT_FOUND,
    }
}

/// Questions to a device.
pub fn control_device(c: &mut Console) -> u32 {
    let [_, command, from, _, to, size] = [0, 1, 2, 3, 4, 5].map(|i| c.a(i));
    match command {
        // Is there a memory stick, and is it ready?
        0x0202_5806 | 0x0202_5801 | 0x0242_5823 if size >= 4 => {
            let value = if command == 0x0202_5801 { 4 } else { 1 };
            c.write_word(to, value);
        }
        // Tells a callback that there is one.
        0x0241_5821 | 0x0201_5804 => {
            let callback = c.read_word(from);
            c.notify(callback, 1);
        }
        // How much room it has: clusters, free ones, sectors of a cluster and their size.
        0x0242_5818 => {
            let list = c.read_word(from);
            let free = c.free_clusters();
            for (i, value) in [CLUSTERS, free, free, 512, 64].into_iter().enumerate() {
                c.write_word(list.wrapping_add(4 * i as u32), value);
            }
        }
        _ => {}
    }
    0
}

/// Questions to a file on the disc.
pub fn control_file(c: &mut Console) -> u32 {
    let [number, command, _, _, to] = [0, 1, 2, 3, 4].map(|i| c.a(i));
    let handle = match c.free_file(number) {
        Ok(handle) => *handle,
        Err(error) => return error,
    };
    match command {
        0x0102_0006 => c.write_word(to, handle.place),
        0x0102_0007 => c.write_long(to, handle.size.into()),
        0x0102_0004 => c.write_word(to, handle.at),
        _ => {}
    }
    0
}

pub fn control_file_async(c: &mut Console) -> u32 {
    begin(c, |c, _| (wide(control_file(c)), 0))
}

/// What kind of thing an open file is on.
pub fn device_kind(c: &mut Console) -> u32 {
    let number = c.a(0);
    if number < FIRST || c.handle(number).is_ok() {
        0x10
    } else {
        errors::BAD_FILE
    }
}

pub fn list_open(c: &mut Console) -> u32 {
    let (to, most, count_to) = (c.a(0), c.a(1), c.a(2));
    let open = |&number: &u32| number < FIRST || c.handle(number).is_ok();
    let mut numbers: Vec<u32> = (0..HANDLES as u32).filter(open).collect();
    if count_to != 0 {
        c.write_word(count_to, numbers.len() as u32);
    }
    numbers.truncate(most as usize);
    c.write_words(to, &numbers);
    numbers.len() as u32
}

pub fn terminal_in(_: &mut Console) -> u32 {
    0
}
pub fn terminal_out(_: &mut Console) -> u32 {
    1
}
pub fn terminal_error(_: &mut Console) -> u32 {
    2
}

/// Whether a function belongs to the system's own code.
pub fn is_own(code: u32) -> bool {
    code >= own::THREAD_ENDS
}

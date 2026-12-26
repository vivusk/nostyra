//! Files on the disc and on the memory stick.

use super::threads::result;
use super::{errors, own, wait, Handle, Wait, HANDLES};
use crate::clock::{MICROSECOND, NEVER};
use crate::console::Console;
use crate::cpu::reg;
use crate::disc::{Entry, SECTOR};

/// Kinds of handles.
pub mod kind {
    pub const DISC_FILE: u8 = 1;
    /// The disc as a whole. Places and sizes count sectors.
    pub const DISC: u8 = 2;
    pub const DISC_DIRECTORY: u8 = 3;
    pub const STICK_FILE: u8 = 4;
    pub const STICK_DIRECTORY: u8 = 5;
    pub const TERMINAL: u8 = 6;
}

/// The first number that programs get for a file. Those before are the terminal's.
const FIRST: u32 = 3;

/// How long the drive takes: for every access, and for so many bytes at a time.
fn duration(bytes: u32) -> u64 {
    (100 + u64::from(bytes) / 8) * MICROSECOND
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
        let parts = rest.split(['/', '\\']);
        parts
            .filter(|part| !part.is_empty() && *part != ".")
            .map(str::to_owned)
            .collect::<Vec<_>>()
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
            let parts = parts();
            if parts.is_empty() && device.starts_with("umd") && !rest.contains('/') {
                Place::WholeDisc
            } else {
                Place::Disc(parts)
            }
        }
        "ms0" | "fatms0" | "fatms" | "ms" => Place::Stick(parts().join("/").to_ascii_uppercase()),
        _ => Place::Nowhere,
    }
}

impl Console {
    fn handle(&mut self, number: u32) -> Result<&mut Handle, u32> {
        self.kernel
            .handles
            .get_mut(number as usize)
            .filter(|handle| handle.is_used)
            .ok_or(errors::BAD_FILE)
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
            Place::Stick(name) => {
                let creates = flags & 0x200 != 0;
                let Some(number) = self.stick.open(&name, creates, flags & 0x400 != 0) else {
                    return errors::NOT_FOUND;
                };
                self.add_handle(Handle {
                    kind: kind::STICK_FILE,
                    place: number,
                    ..Handle::default()
                })
            }
            Place::Nowhere => errors::NOT_FOUND,
        }
    }

    fn find_on_disc(&mut self, parts: &[String]) -> Option<Entry> {
        self.disc.as_mut()?.find(parts)
    }

    /// Reads into the program's memory. Gives what the function returns, and how many bytes
    /// it were.
    fn read_file(&mut self, number: u32, to: u32, size: u32) -> (u32, u32) {
        let handle = match self.handle(number) {
            Ok(handle) => *handle,
            Err(error) => return (error, 0),
        };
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
                let data = self.stick.read(handle.place, handle.at, size);
                let count = data.len() as u32;
                (data, count)
            }
            _ => return (0, 0),
        };
        self.write_bytes(to, &bytes);
        if let Ok(handle) = self.handle(number) {
            handle.at += count;
        }
        (count, bytes.len() as u32)
    }

    fn write_file(&mut self, number: u32, from: u32, size: u32) -> u32 {
        if number == 1 || number == 2 {
            let text = self.read_bytes(from, size.min(4096) as usize);
            self.say(&String::from_utf8_lossy(&text));
            return size;
        }
        let handle = match self.handle(number) {
            Ok(handle) => *handle,
            Err(error) => return error,
        };
        if handle.kind != kind::STICK_FILE {
            return errors::BAD_FILE;
        }
        let size = self.room(from, size);
        let bytes = self.read_bytes(from, size as usize);
        self.stick.write(handle.place, handle.at, &bytes);
        if let Ok(handle) = self.handle(number) {
            handle.at += size;
        }
        size
    }

    fn seek(&mut self, number: u32, offset: i64, whence: u32) -> Result<u64, u32> {
        let mut handle = *self.handle(number)?;
        if handle.kind == kind::STICK_FILE {
            handle.size = self.stick.size(handle.place);
        }
        let from = match whence {
            0 => 0,
            1 => i64::from(handle.at),
            2 => i64::from(handle.size),
            _ => return Err(errors::BAD_ARGUMENT),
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
        let busy_until = self.clock + duration(bytes);
        match self.handle(number) {
            Ok(handle) => {
                handle.result = result;
                handle.has_result = true;
                handle.busy_until = busy_until;
                0
            }
            Err(error) => error,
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
        self.write_word(to + 4, attributes);
        self.write_long(to + 8, entry.size.into());
        // Three dates: 2005-01-01.
        for date in 0..3 {
            self.write_bytes(to + 16 + 16 * date, &[0xD5, 7, 1, 0, 1, 0]);
        }
        self.write_word(to + 64, entry.sector);
    }

    fn look(&mut self, path: &str) -> Option<Entry> {
        match place(path) {
            Place::Disc(parts) => self.find_on_disc(&parts),
            Place::Sectors(sector, size) => Some(Entry {
                name: String::new(),
                sector,
                size,
                is_directory: false,
            }),
            Place::Stick(name) => self.stick.look(&name),
            _ => None,
        }
    }

    /// The path that a program gives.
    pub fn path(&self, address: u32) -> String {
        self.read_text(address, 1024)
    }
}

/// A 64-bit number as the result.
fn long(c: &mut Console, value: u64) -> u32 {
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
    let number = c.a(0);
    result(c.handle(number).map(|handle| {
        *handle = Handle::default();
        0
    }))
}

pub fn close_async(c: &mut Console) -> u32 {
    let number = c.a(0);
    if let Ok(handle) = c.handle(number) {
        handle.closes = true;
    }
    c.later(number, 0, 0)
}

pub fn read(c: &mut Console) -> u32 {
    let (result, bytes) = c.read_file(c.a(0), c.a(1), c.a(2));
    if result as i32 > 0 {
        c.delay(duration(bytes), result);
    }
    result
}

pub fn read_async(c: &mut Console) -> u32 {
    let number = c.a(0);
    let (result, bytes) = c.read_file(number, c.a(1), c.a(2));
    c.later(number, wide(result), bytes)
}

pub fn write(c: &mut Console) -> u32 {
    c.write_file(c.a(0), c.a(1), c.a(2))
}

pub fn write_async(c: &mut Console) -> u32 {
    let number = c.a(0);
    let result = c.write_file(number, c.a(1), c.a(2));
    c.later(number, wide(result), c.a(2))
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
    let number = c.a(0);
    let result = c.seek(number, far(c), c.a(4)).unwrap_or_else(wide);
    c.later(number, result, 0)
}

pub fn seek_short(c: &mut Console) -> u32 {
    let offset = i64::from(c.a(1) as i32);
    match c.seek(c.a(0), offset, c.a(2)) {
        Ok(at) => at as u32,
        Err(error) => error,
    }
}

pub fn seek_short_async(c: &mut Console) -> u32 {
    let number = c.a(0);
    let offset = i64::from(c.a(1) as i32);
    let result = c.seek(number, offset, c.a(2)).unwrap_or_else(wide);
    c.later(number, result, 0)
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
        *handle = Handle::default();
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
    let kind = if matches!(place(&path), Place::Stick(_)) {
        kind::STICK_DIRECTORY
    } else {
        kind::DISC_DIRECTORY
    };
    c.add_handle(Handle {
        kind,
        place: entry.sector,
        size: entry.size,
        ..Handle::default()
    })
}

pub fn read_directory(c: &mut Console) -> u32 {
    let (number, to) = (c.a(0), c.a(1));
    let handle = match c.handle(number) {
        Ok(handle) => {
            handle.at += 1;
            *handle
        }
        Err(error) => return error,
    };
    let index = handle.at as usize - 1;
    let entry = if handle.kind == kind::STICK_DIRECTORY {
        c.stick.list(handle.place).into_iter().nth(index)
    } else {
        let disc = c.disc.as_mut();
        disc.and_then(|disc| disc.list(handle.place, handle.size).into_iter().nth(index))
    };
    let Some(entry) = entry else {
        return 0;
    };
    c.write_stat(to, &entry);
    let mut name = [0; 256];
    let bytes = entry.name.as_bytes();
    let count = bytes.len().min(255);
    name[..count].copy_from_slice(&bytes[..count]);
    c.write_bytes(to + 88, &name);
    1
}

pub fn make_directory(c: &mut Console) -> u32 {
    match place(&c.path(c.a(0))) {
        Place::Stick(name) => {
            c.stick.make_directory(&name);
            0
        }
        _ => errors::NOT_FOUND,
    }
}

pub fn remove(c: &mut Console) -> u32 {
    match place(&c.path(c.a(0))) {
        Place::Stick(name) if c.stick.remove(&name) => 0,
        _ => errors::NOT_FOUND,
    }
}

pub fn rename(c: &mut Console) -> u32 {
    match (place(&c.path(c.a(0))), place(&c.path(c.a(1)))) {
        (Place::Stick(from), Place::Stick(to)) if c.stick.rename(&from, &to) => 0,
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
            for (i, value) in [0x1_0000, 0xC000, 0xC000, 512, 64].into_iter().enumerate() {
                c.write_word(list + 4 * i as u32, value);
            }
        }
        _ => {}
    }
    0
}

/// Questions to a file on the disc.
pub fn control_file(c: &mut Console) -> u32 {
    let [number, command, _, _, to] = [0, 1, 2, 3, 4].map(|i| c.a(i));
    let handle = match c.handle(number) {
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

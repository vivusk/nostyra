//! Files on discs and memory cards in the built-in BIOS, and starting programs from them.

use disc_image::iso9660_root::{read_extent, Extent};
use disc_image::DiscReader;

use crate::bios::{place, reg, stub, stub_address};
use crate::card::Card;
use crate::console::Console;

/// Reasons for a failure, as programs ask for them.
mod error {
    pub const NOT_FOUND: u32 = 2;
    pub const HANDLE: u32 = 9;
    pub const GENERAL: u32 = 0x10;
    pub const EXISTS: u32 = 0x11;
    pub const DEVICE: u32 = 0x13;
    pub const POSITION: u32 = 0x16;
    pub const HANDLES: u32 = 0x18;
    pub const SPACE: u32 = 0x1C;
}

/// Offsets in a file control block.
mod file {
    pub const SIZE: u32 = 0x2C;
    pub const COUNT: u32 = 16;
    pub const MODE: u32 = 0;
    pub const PORT: u32 = 4;
    pub const POSITION: u32 = 0x10;
    pub const FLAGS: u32 = 0x14;
    pub const ERROR: u32 = 0x18;
    pub const DEVICE: u32 = 0x1C;
    pub const LENGTH: u32 = 0x20;
    /// First sector on the disc, or first block on the card.
    pub const START: u32 = 0x24;
    pub const NUMBER: u32 = 0x28;
}

mod mode {
    pub const CREATE: u32 = 1 << 9;
    pub const DOES_NOT_WAIT: u32 = 1 << 15;
}

const DEVICE_SIZE: u32 = 0x50;
const DEVICE_COUNT: u32 = 10;
const BLOCK: u32 = 0x2000;
const BLOCKS: u32 = 15;
const NAME_LENGTH: usize = 20;
const FAILURE: u32 = u32::MAX;
/// No program is larger.
const MAX_PROGRAM: usize = 0x20_0800;

/// Devices in the order of their control blocks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Device {
    Console,
    Disc,
    Card,
}

const DEVICES: [(Device, &str, &str, u32, u32); 3] = [
    (Device::Console, "tty", "CONSOLE", 1, 1),
    (Device::Disc, "cdrom", "CD-ROM", 0x14, 0x800),
    (Device::Card, "bu", "MEMORY CARD", 0x14, 0x80),
];

/// Whether a name fits. `?` stands for any character, `*` for the whole rest.
fn matches(pattern: &[u8], name: &[u8]) -> bool {
    let mut name = name.iter();
    for &wanted in pattern {
        match (wanted, name.next()) {
            (b'*', _) => return true,
            (_, None) => return wanted == b'?',
            (b'?', _) => {}
            (_, Some(&found)) if found == wanted => {}
            _ => return false,
        }
    }
    name.next().is_none()
}

/// States of a block in a card's directory.
mod block {
    pub const FIRST: u8 = 0x51;
    pub const MIDDLE: u8 = 0x52;
    pub const LAST: u8 = 0x53;
    /// The same with these bits: deleted.
    pub const IS_FREE: u8 = 0xF0;
    pub const FREE: u8 = 0xA0;
}

/// The directory of a memory card. Blocks count from 1, as their frames do.
impl Card {
    pub(crate) fn name(&self, block: u32) -> &[u8] {
        let name = &self.sector(block)[0xA..0xA + NAME_LENGTH + 1];
        let length = name.iter().position(|&byte| byte == 0);
        &name[..length.unwrap_or(NAME_LENGTH)]
    }

    fn length(&self, block: u32) -> u32 {
        let frame = self.sector(block);
        u32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]).min(BLOCKS * BLOCK)
    }

    /// The next file that fits, from a block on.
    fn find(&self, pattern: &[u8], from: u32, state: u8) -> Option<u32> {
        (from..=BLOCKS)
            .find(|&block| self.sector(block)[0] == state && matches(pattern, self.name(block)))
    }

    fn next_block(&self, block: u32) -> Option<u32> {
        let frame = self.sector(block);
        let next = u32::from(u16::from_le_bytes([frame[8], frame[9]]));
        (next < BLOCKS).then_some(next + 1)
    }

    /// All blocks of a file, even if a damaged card ties them into a ring.
    fn chain(&self, first: u32) -> Vec<u32> {
        let mut blocks = vec![first];
        while let Some(next) = self.next_block(blocks[blocks.len() - 1]) {
            if blocks.contains(&next) {
                break;
            }
            blocks.push(next);
        }
        blocks
    }

    /// The sector that holds a position within a file.
    fn sector_of(&self, first: u32, position: u32) -> Option<u32> {
        let chain = self.chain(first);
        let block = chain.get((position / BLOCK) as usize)?;
        Some(block * 64 + position % BLOCK / 0x80)
    }

    fn create(&mut self, name: &[u8], count: u32) -> Option<u32> {
        let free: Vec<u32> = (1..=BLOCKS)
            .filter(|&block| self.sector(block)[0] & block::IS_FREE == block::FREE)
            .take(count as usize)
            .collect();
        if count == 0 || free.len() < count as usize {
            return None;
        }
        for (i, &block) in free.iter().enumerate() {
            let next = free.get(i + 1);
            self.change_frame(block, |frame| {
                frame.fill(0);
                frame[0] = match (i, next) {
                    (0, _) => block::FIRST,
                    (_, Some(_)) => block::MIDDLE,
                    _ => block::LAST,
                };
                let next = next.map_or(0xFFFF, |&next| next as u16 - 1);
                frame[8..10].copy_from_slice(&next.to_le_bytes());
                if i == 0 {
                    frame[4..8].copy_from_slice(&(count * BLOCK).to_le_bytes());
                    let length = name.len().min(NAME_LENGTH);
                    frame[0xA..0xA + length].copy_from_slice(&name[..length]);
                }
            });
        }
        Some(free[0])
    }

    /// Deletes a file, or brings it back.
    fn set_deleted(&mut self, first: u32, is_deleted: bool) {
        for block in self.chain(first) {
            self.change_frame(block, |frame| {
                let bits = if is_deleted { block::FREE } else { 0x50 };
                frame[0] = bits | frame[0] & 0xF;
            });
        }
    }
}

struct Path {
    device: Device,
    port: u32,
    name: Vec<u8>,
}

impl Console {
    /// Tables of devices and open files.
    pub(crate) fn install_devices(&mut self) {
        self.poke32(place::DEVICES, place::DEVICE_BLOCKS);
        self.poke32(place::DEVICES + 4, DEVICE_SIZE * DEVICE_COUNT);
        self.poke32(place::FILES, place::FILE_BLOCKS);
        self.poke32(place::FILES + 4, file::SIZE * file::COUNT);
        let mut text = place::DEVICE_NAMES;
        for (i, (_, name, long_name, flags, sector)) in DEVICES.into_iter().enumerate() {
            let block = place::DEVICE_BLOCKS + DEVICE_SIZE * i as u32;
            let mut texts = [0; 2];
            for (target, name) in texts.iter_mut().zip([name, long_name]) {
                *target = text;
                for byte in name.bytes() {
                    self.poke8(text, byte);
                    text += 1;
                }
                text += 1;
            }
            for (offset, value) in [(0, texts[0]), (4, flags), (8, sector), (0xC, texts[1])] {
                self.poke32(block + offset, value);
            }
        }
        for n in 0..file::COUNT {
            self.poke32(place::FILE_BLOCKS + n * file::SIZE + file::NUMBER, n);
        }
        for n in 0..2 {
            let block = place::FILE_BLOCKS + n * file::SIZE;
            self.poke32(block + file::MODE, n + 1);
            self.poke32(block + file::FLAGS, 1);
            self.poke32(block + file::DEVICE, place::DEVICE_BLOCKS);
        }
    }

    fn read_text(&self, address: u32, most: usize) -> Vec<u8> {
        (0..most as u32)
            .map(|i| self.peek8(address.wrapping_add(i)))
            .take_while(|&byte| byte != 0)
            .collect()
    }

    fn fail(&mut self, reason: u32, result: u32) {
        self.poke32(place::FILE_ERROR, reason);
        self.give(result);
    }

    fn parse_path(&self, address: u32) -> Option<Path> {
        let text = self.read_text(address, 0x80);
        let colon = text.iter().position(|&byte| byte == b':')?;
        let (device, name) = (&text[..colon], &text[colon + 1..]);
        let letters = device
            .iter()
            .rposition(|byte| !byte.is_ascii_hexdigit())
            .map_or(0, |at| at + 1);
        let port = device[letters..].iter().fold(0_u32, |port, &digit| {
            port << 4 | (digit as char).to_digit(16).unwrap_or(0)
        });
        let (device, ..) = *DEVICES
            .iter()
            .find(|(_, name, ..)| name.as_bytes() == &device[..letters])?;
        Some(Path {
            device,
            port,
            name: name.to_vec(),
        })
    }

    fn file_block(&self, handle: u32) -> Option<u32> {
        let block = place::FILE_BLOCKS + handle.min(file::COUNT) * file::SIZE;
        (handle < file::COUNT && self.peek32(block + file::MODE) != 0).then_some(block)
    }

    fn device_of(&self, block: u32) -> Device {
        let device = self
            .peek32(block + file::DEVICE)
            .wrapping_sub(place::DEVICE_BLOCKS);
        DEVICES
            .get((device / DEVICE_SIZE) as usize)
            .map_or(Device::Console, |(device, ..)| *device)
    }

    /// The card in a slot: 0x00 or 0x10. The slots between belong to multitaps.
    pub(crate) fn card(&mut self, port: u32) -> Option<&mut Card> {
        let port = match port {
            0 => 0,
            0x10 => 1,
            _ => return None,
        };
        Some(&mut self.ports[port].card)
    }

    /// A file on the disc; names without a leading backslash start in the current directory.
    fn find_on_disc(&mut self, name: &[u8]) -> Option<Extent> {
        let mut path = if name.first() == Some(&b'\\') {
            Vec::new()
        } else {
            self.read_text(place::DIRECTORY, 0x80)
        };
        path.push(b'\\');
        path.extend(name);
        let path = String::from_utf8_lossy(&path).into_owned();
        let parts: Vec<&str> = path
            .split(['\\', '/'])
            .filter(|part| !part.is_empty())
            .map(|part| part.split(';').next().unwrap_or(part))
            .collect();
        if self.cdrom.is_open {
            return None;
        }
        let volume = self.discs.volume()?;
        let image = &mut self.discs.current_mut()?.image;
        volume.find_path(image, &parts).ok().flatten()
    }

    pub(crate) fn file_function(&mut self, number: u32, pc: u32) {
        if let Some(port) = self.card_of_function(number) {
            if self.waits_for_card(port) {
                return self.wait_at(pc);
            }
        }
        match number {
            0x32 => self.open_file(),
            0x33 => self.seek_file(),
            0x34 => {
                let (handle, target, length) = (self.arg(0), self.arg(1), self.arg(2));
                self.read_file(handle, target, length);
            }
            0x35 => {
                let (handle, source, length) = (self.arg(0), self.arg(1), self.arg(2));
                self.write_file(handle, source, length);
            }
            0x36 => match self.file_block(self.arg(0)) {
                Some(block) => {
                    self.poke32(block + file::MODE, 0);
                    self.give(self.arg(0));
                }
                None => self.fail(error::HANDLE, FAILURE),
            },
            0x37 => self.fail(error::POSITION, FAILURE),
            0x3A => {
                self.read_file(self.arg(0), place::FILE_BYTE, 1);
                if self.cpu.r[reg::V0] == 1 {
                    let byte = self.peek8(place::FILE_BYTE) as i8;
                    self.give(byte as u32);
                }
            }
            0x3B => {
                self.poke8(place::FILE_BYTE, self.arg(0) as u8);
                self.write_file(self.arg(1), place::FILE_BYTE, 1);
            }
            0x40 => {
                let Some(path) = self.parse_path(self.arg(0)) else {
                    return self.fail(error::DEVICE, 0);
                };
                for (i, &byte) in path.name.iter().chain(&[0]).enumerate() {
                    self.poke8(place::DIRECTORY + i as u32, byte);
                }
                self.give(1);
            }
            0x41 | 0x44..=0x46 => self.change_card(number),
            0x42 => self.find_first(),
            0x43 => {
                let entry = self.arg(0);
                self.find_next(entry);
            }
            0x54 => self.give(self.peek32(place::FILE_ERROR)),
            0x55 => {
                let reason = self
                    .file_block(self.arg(0))
                    .map_or(FAILURE, |block| self.peek32(block + file::ERROR));
                self.give(reason);
            }
            _ => {
                let is_known = self.parse_path(self.arg(0)).is_some();
                self.give(is_known.into());
            }
        }
    }

    /// The card that a function reads or writes.
    fn card_of_function(&self, number: u32) -> Option<u32> {
        match number {
            0x32 | 0x41 | 0x42 | 0x44..=0x46 => {
                let path = self.parse_path(self.arg(0))?;
                (path.device == Device::Card).then_some(path.port)
            }
            0x34 | 0x35 => {
                let block = self.file_block(self.arg(0))?;
                let is_card = self.device_of(block) == Device::Card;
                is_card.then(|| self.peek32(block + file::PORT))
            }
            _ => None,
        }
    }

    fn open_file(&mut self) {
        let (path, wanted) = (self.parse_path(self.arg(0)), self.arg(1));
        let Some(path) = path else {
            return self.fail(error::DEVICE, FAILURE);
        };
        let free = (0..file::COUNT)
            .find(|n| self.peek32(place::FILE_BLOCKS + n * file::SIZE + file::MODE) == 0);
        let Some(handle) = free else {
            return self.fail(error::HANDLES, FAILURE);
        };
        let found = match path.device {
            Device::Console => Ok((0, 0)),
            Device::Disc => self
                .find_on_disc(&path.name)
                .map(|extent| (extent.lba, extent.size))
                .ok_or(error::NOT_FOUND),
            Device::Card => match self.card(path.port).filter(|card| card.is_formatted()) {
                None => Err(error::GENERAL),
                Some(card) => match card.find(&path.name, 1, block::FIRST) {
                    Some(_) if wanted & mode::CREATE != 0 => Err(error::EXISTS),
                    Some(block) => Ok((block, card.length(block))),
                    None if wanted & mode::CREATE == 0 => Err(error::NOT_FOUND),
                    None => match card.create(&path.name, wanted >> 16) {
                        Some(block) => Ok((block, card.length(block))),
                        None => Err(error::SPACE),
                    },
                },
            },
        };
        let (start, length) = match found {
            Ok(found) => found,
            Err(reason) => return self.fail(reason, FAILURE),
        };
        let device = DEVICES
            .iter()
            .position(|(device, ..)| *device == path.device)
            .unwrap_or(0) as u32;
        let block = place::FILE_BLOCKS + handle * file::SIZE;
        for (offset, value) in [
            // Any other value than 0 marks the block as used.
            (file::MODE, wanted.max(1)),
            (file::PORT, path.port),
            (file::POSITION, 0),
            (file::FLAGS, DEVICES[device as usize].3),
            (file::ERROR, 0),
            (file::DEVICE, place::DEVICE_BLOCKS + device * DEVICE_SIZE),
            (file::LENGTH, length),
            (file::START, start),
            (file::NUMBER, handle),
        ] {
            self.poke32(block + offset, value);
        }
        self.give(handle);
    }

    fn seek_file(&mut self) {
        let Some(block) = self.file_block(self.arg(0)) else {
            return self.fail(error::HANDLE, FAILURE);
        };
        let base = match self.arg(2) {
            0 => 0,
            1 => self.peek32(block + file::POSITION),
            _ => return self.fail(error::POSITION, FAILURE),
        };
        let position = base.wrapping_add(self.arg(1));
        self.poke32(block + file::POSITION, position);
        self.give(position);
    }

    /// What a transfer needs to know: the sectors, and how much there is.
    fn prepare_transfer(&mut self, block: u32, length: u32, sector: u32) -> Option<(u32, u32)> {
        let position = self.peek32(block + file::POSITION);
        let end = self
            .peek32(block + file::LENGTH)
            .checked_next_multiple_of(sector)
            .unwrap_or(0);
        if position >= end || !(position | length).is_multiple_of(sector) {
            self.poke32(block + file::ERROR, error::POSITION);
            self.fail(error::POSITION, FAILURE);
            return None;
        }
        Some((position, length.min(end - position)))
    }

    /// The transfer is over: moves on, and tells programs that did not wait.
    fn end_transfer(&mut self, handle: u32, block: u32, position: u32, length: u32) {
        self.poke32(block + file::POSITION, position + length);
        if self.device_of(block) == Device::Card
            && self.peek32(block + file::MODE) & mode::DOES_NOT_WAIT != 0
        {
            let port = self.peek32(block + file::PORT);
            self.announce_card_file(port, handle);
            return self.give(0);
        }
        self.give(length);
    }

    fn read_file(&mut self, handle: u32, target: u32, length: u32) {
        let Some(block) = self.file_block(handle) else {
            return self.fail(error::HANDLE, FAILURE);
        };
        let start = self.peek32(block + file::START);
        match self.device_of(block) {
            // Nobody types.
            Device::Console => self.give(0),
            Device::Disc => {
                let Some((position, length)) = self.prepare_transfer(block, length, 0x800) else {
                    return;
                };
                let first = start.wrapping_add(position / 0x800);
                if !self.read_disc(first, length / 0x800, target) {
                    self.poke32(block + file::ERROR, error::GENERAL);
                    return self.fail(error::GENERAL, FAILURE);
                }
                self.end_transfer(handle, block, position, length);
            }
            Device::Card => {
                let Some((position, length)) = self.prepare_transfer(block, length, 0x80) else {
                    return;
                };
                let port = self.peek32(block + file::PORT);
                for offset in (0..length).step_by(0x80) {
                    let found = self.card(port).and_then(|card| {
                        let sector = card.sector_of(start, position + offset)?;
                        Some(card.sector(sector))
                    });
                    let Some(sector) = found else {
                        return self.fail(error::GENERAL, FAILURE);
                    };
                    let mut content = [0; 0x80];
                    content.copy_from_slice(sector);
                    self.poke_bytes(target.wrapping_add(offset), &content);
                }
                self.end_transfer(handle, block, position, length);
            }
        }
    }

    fn write_file(&mut self, handle: u32, source: u32, length: u32) {
        let Some(block) = self.file_block(handle) else {
            return self.fail(error::HANDLE, FAILURE);
        };
        match self.device_of(block) {
            Device::Disc => self.give(0),
            Device::Console => {
                let length = length.min(0x1_0000);
                for i in 0..length {
                    let byte = self.peek8(source.wrapping_add(i));
                    self.print_byte(byte);
                }
                self.give(length);
            }
            Device::Card => {
                let Some((position, length)) = self.prepare_transfer(block, length, 0x80) else {
                    return;
                };
                let start = self.peek32(block + file::START);
                let port = self.peek32(block + file::PORT);
                for offset in (0..length).step_by(0x80) {
                    let mut content = [0; 0x80];
                    for (i, byte) in content.iter_mut().enumerate() {
                        *byte = self.peek8(source.wrapping_add(offset + i as u32));
                    }
                    let found = self.card(port).and_then(|card| {
                        let sector = card.sector_of(start, position + offset)?;
                        Some(card.sector_mut(sector))
                    });
                    let Some(sector) = found else {
                        return self.fail(error::GENERAL, FAILURE);
                    };
                    sector.copy_from_slice(&content);
                }
                self.end_transfer(handle, block, position, length);
            }
        }
    }

    pub(crate) fn poke_bytes(&mut self, address: u32, bytes: &[u8]) {
        for (i, &byte) in bytes.iter().enumerate() {
            self.poke8(address.wrapping_add(i as u32), byte);
        }
    }

    /// Reads sectors of user data at once, without the time that the drive takes.
    fn read_disc(&mut self, first: u32, count: u32, target: u32) -> bool {
        if self.cdrom.is_open {
            return false;
        }
        // More does not fit into memory.
        for i in 0..count.min(0x400) {
            let Some(disc) = self.discs.current_mut() else {
                return false;
            };
            let Ok(sector) = disc.image.read_user_data(first.wrapping_add(i)) else {
                return false;
            };
            self.poke_bytes(target.wrapping_add(i * 0x800), &sector);
        }
        self.clock += 2000;
        true
    }

    fn change_card(&mut self, number: u32) {
        let Some(path) = self.parse_path(self.arg(0)) else {
            return self.fail(error::DEVICE, 0);
        };
        if path.device != Device::Card {
            return self.fail(error::GENERAL, 0);
        }
        let new_name = self.parse_path(self.arg(1)).map(|path| path.name);
        let Some(card) = self.card(path.port) else {
            return self.fail(error::GENERAL, 0);
        };
        if number == 0x41 {
            card.format();
            return self.give(1);
        }
        let state = if number == 0x46 {
            block::FREE | 1
        } else {
            block::FIRST
        };
        let Some(first) = card.find(&path.name, 1, state) else {
            return self.fail(error::NOT_FOUND, 0);
        };
        match number {
            0x45 => card.set_deleted(first, true),
            0x46 => {
                let name = card.name(first).to_vec();
                if card.find(&name, 1, block::FIRST).is_some() {
                    return self.fail(error::EXISTS, 0);
                }
                card.set_deleted(first, false);
            }
            _ => {
                let Some(name) = new_name else {
                    return self.fail(error::DEVICE, 0);
                };
                if card.find(&name, 1, block::FIRST).is_some() {
                    return self.fail(error::EXISTS, 0);
                }
                card.change_frame(first, |frame| {
                    frame[0xA..0x1F].fill(0);
                    let length = name.len().min(NAME_LENGTH);
                    frame[0xA..0xA + length].copy_from_slice(&name[..length]);
                });
            }
        }
        self.give(1);
    }

    fn find_first(&mut self) {
        let Some(path) = self.parse_path(self.arg(0)) else {
            return self.give(0);
        };
        let entry = self.arg(1);
        if path.device == Device::Disc {
            let Some(extent) = self.find_on_disc(&path.name) else {
                return self.give(0);
            };
            let name = path.name.rsplit(|&byte| byte == b'\\').next();
            self.poke32(place::SEARCH, 0);
            return self.give_entry(entry, name.unwrap_or(&[]), 0, extent.size, extent.lba);
        }
        self.poke32(place::SEARCH, 1);
        self.poke32(place::SEARCH + 4, path.port);
        let length = path.name.len().min(NAME_LENGTH + 1);
        self.poke_bytes(place::SEARCH + 8, &path.name[..length]);
        self.poke8(place::SEARCH + 8 + length as u32, 0);
        self.find_next(entry);
    }

    fn find_next(&mut self, entry: u32) {
        let from = self.peek32(place::SEARCH);
        let port = self.peek32(place::SEARCH + 4);
        let pattern = self.read_text(place::SEARCH + 8, NAME_LENGTH + 1);
        let finds_deleted = self.peek32(place::CARD_FIND_MODE) != 0;
        let state = if finds_deleted {
            block::FREE | 1
        } else {
            block::FIRST
        };
        let card = self
            .card(port)
            .filter(|card| from > 0 && card.is_formatted());
        // Without a star the name has to fit as a whole; an empty one fits every file.
        let pattern = if pattern.is_empty() {
            b"*".to_vec()
        } else {
            pattern
        };
        let found = card.and_then(|card| {
            let block = card.find(&pattern, from, state)?;
            Some((block, card.name(block).to_vec(), card.length(block)))
        });
        let Some((block, name, length)) = found else {
            self.poke32(place::SEARCH, 0);
            return self.give(0);
        };
        self.poke32(place::SEARCH, block + 1);
        let attribute = if finds_deleted { 0xA0 } else { 0x50 };
        self.give_entry(entry, &name, attribute, length, block * 64);
    }

    fn give_entry(&mut self, entry: u32, name: &[u8], attribute: u32, size: u32, sector: u32) {
        self.fill(entry, 0, 0x14);
        self.poke_bytes(entry, &name[..name.len().min(0x14)]);
        for (offset, value) in [(0x14, attribute), (0x18, size), (0x20, sector)] {
            self.poke32(entry.wrapping_add(offset), value);
        }
        self.give(entry);
    }

    /// Functions for the disc drive, and for programs on discs.
    pub(crate) fn disc_function(&mut self, number: u32, pc: u32) {
        match number {
            0x41 | 0x42 => {
                let (name, target) = (self.arg(0), self.arg(1));
                let is_loaded = self.load_program(name, target, number == 0x42);
                self.give(is_loaded.into());
            }
            0x43 => {
                let (header, parameters) = (self.arg(0), [self.arg(1), self.arg(2)]);
                self.execute(header, parameters);
            }
            0x51 => self.load_and_execute(pc),
            0xA4 => {
                let extent = self
                    .parse_path(self.arg(0))
                    .and_then(|path| self.find_on_disc(&path.name));
                self.give(extent.map_or(FAILURE, |extent| extent.lba));
            }
            0xA5 => {
                let (count, sector, target) = (self.arg(0), self.arg(1), self.arg(2));
                let is_read = self.read_disc(sector, count, target);
                self.give(if is_read { count } else { FAILURE });
            }
            0xA6 => {
                let status = self.cdrom.status();
                self.cdrom.was_open = self.cdrom.is_open;
                self.give(status.into());
            }
            0x78 => {
                let position = [0, 1, 2].map(|i| self.peek8(self.arg(0).wrapping_add(i)));
                let [m, s, f] = position.map(|n| u32::from(n >> 4) * 10 + u32::from(n & 15));
                self.cdrom.target = (m * 60 + s) * 75 + f;
                self.tell_about_disc(&[0x20]);
            }
            0x7C => {
                let status = self.cdrom.status();
                self.cdrom.was_open = self.cdrom.is_open;
                self.poke8(self.arg(0), status);
                self.tell_about_disc(&[0x20]);
            }
            0x7E => {
                let (count, target) = (self.arg(0), self.arg(1));
                let first = self.cdrom.target.saturating_sub(150);
                let is_read = self.read_disc(first, count, target);
                self.tell_about_disc(if is_read {
                    &[0x20, 0x80, 0x10]
                } else {
                    &[0x8000]
                });
            }
            _ => self.tell_about_disc(&[0x20]),
        }
    }

    /// Marks events as delivered; none of them calls the program.
    fn tell_about_disc(&mut self, specs: &[u32]) {
        for &spec in specs {
            self.mark_event(0xF000_0003, spec);
        }
        self.give(1);
    }

    /// Loads a program's header, and the program itself. The part of the header that
    /// programs know goes to `target`.
    fn load_program(&mut self, name: u32, target: u32, with_body: bool) -> bool {
        let Some(path) = self.parse_path(name) else {
            return false;
        };
        let Some(content) = self.read_program(&path.name) else {
            return false;
        };
        self.poke_bytes(target, &content[0x10..0x4C]);
        if with_body {
            self.place_program(&content);
            self.code.tags.fill(u32::MAX);
        }
        true
    }

    fn read_program(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        let extent = self.find_on_disc(name)?;
        let image = &mut self.discs.current_mut()?.image;
        let content = read_extent(image, extent, MAX_PROGRAM).ok()?;
        (content.len() >= 0x800 && content.starts_with(b"PS-X EXE")).then_some(content)
    }

    /// Calls a loaded program.
    fn execute(&mut self, header: u32, [first, second]: [u32; 2]) {
        let field = |console: &Self, offset| console.peek32(header.wrapping_add(offset));
        for (offset, register) in [
            (0x28, reg::SP),
            (0x2C, reg::FP),
            (0x30, reg::GP),
            (0x34, reg::RA),
            (0x38, reg::S0),
        ] {
            self.poke32(header.wrapping_add(offset), self.cpu.r[register]);
        }
        let (clear, size) = (field(self, 0x18), field(self, 0x1C));
        self.fill(clear, 0, size);
        if field(self, 0x20) != 0 {
            let stack = field(self, 0x20).wrapping_add(field(self, 0x24));
            self.cpu.r[reg::SP] = stack;
            self.cpu.r[reg::FP] = stack;
        }
        self.cpu.r[reg::GP] = field(self, 4);
        self.cpu.r[reg::S0] = header;
        self.cpu.r[reg::A0] = first;
        self.cpu.r[reg::A0 + 1] = second;
        let start = field(self, 0);
        self.call(start, stub::PROGRAM_DONE);
    }

    /// The program that `execute` called has returned.
    pub(crate) fn return_from_program(&mut self) {
        let header = self.cpu.r[reg::S0];
        for (offset, register) in [
            (0x28, reg::SP),
            (0x2C, reg::FP),
            (0x30, reg::GP),
            (0x34, reg::RA),
            (0x38, reg::S0),
        ] {
            self.cpu.r[register] = self.peek32(header.wrapping_add(offset));
        }
        self.cpu.pc = self.cpu.r[reg::RA];
        self.give(1);
    }

    fn load_and_execute(&mut self, pc: u32) {
        let (name, base, offset) = (self.arg(0), self.arg(1), self.arg(2));
        let header = place::PROGRAM_HEADER;
        if !self.load_program(name, header, true) {
            return self.halt(pc);
        }
        self.allow_interrupts();
        self.poke32(header + 0x20, base);
        self.poke32(header + 0x24, offset);
        self.execute(header, [1, 0]);
        self.cpu.r[reg::RA] = stub_address(stub::LOST);
    }

    /// Starts the program that the disc in the drive names.
    pub(crate) fn start_disc(&mut self) -> Result<(), String> {
        let mut name = b"PSX.EXE".to_vec();
        let mut settings = [0x10, 4, 0x801F_FF00];
        if let Some(extent) = self.find_on_disc(b"\\SYSTEM.CNF") {
            let image = self.discs.current_mut().map(|disc| &mut disc.image);
            let text = image.and_then(|image| read_extent(image, extent, 0x800).ok());
            let text = String::from_utf8_lossy(&text.unwrap_or_default()).into_owned();
            for text in text.lines() {
                let Some((key, value)) = text.split_once('=') else {
                    continue;
                };
                let value = value.trim();
                let number = u32::from_str_radix(
                    value
                        .split(|c: char| !c.is_ascii_hexdigit())
                        .next()
                        .unwrap_or(""),
                    16,
                );
                match (key.trim().to_ascii_uppercase().as_str(), number) {
                    ("BOOT", _) => {
                        let mut words = value.splitn(2, [' ', '\t']);
                        let path = words.next().unwrap_or("");
                        let path = path.split_once(':').map_or(path, |(_, path)| path);
                        name = [b"\\", path.trim_start_matches('\\').as_bytes()].concat();
                        let rest = words.next().unwrap_or("").trim();
                        let length = rest.len().min(0x7F);
                        self.poke_bytes(place::PROGRAM_ARGUMENTS, &rest.as_bytes()[..length]);
                    }
                    ("EVENT", Ok(number)) => settings[0] = number,
                    ("TCB", Ok(number)) => settings[1] = number,
                    ("STACK", Ok(number)) => settings[2] = number,
                    _ => {}
                }
            }
        }
        let content = self.read_program(&name).ok_or_else(|| {
            format!(
                "The disc has no program to start ({}).",
                String::from_utf8_lossy(&name)
            )
        })?;
        let [events, threads, stack] = settings;
        self.configure(events, threads, stack);
        self.place_program(&content);
        let header = place::PROGRAM_HEADER;
        self.poke_bytes(header, &content[0x10..0x4C]);
        if self.peek32(header + 0x20) == 0 || stack != 0 {
            self.poke32(header + 0x20, stack);
            self.poke32(header + 0x24, 0);
        }
        self.execute(header, [1, 0]);
        self.cpu.r[reg::RA] = stub_address(stub::LOST);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_wildcards() {
        assert!(matches(b"BISLPS-1", b"BISLPS-1"));
        assert!(!matches(b"BISLPS-1", b"BISLPS-12"));
        assert!(!matches(b"BISLPS-12", b"BISLPS-1"));
        assert!(matches(b"BI*", b"BISLPS-1") && matches(b"*", b""));
        assert!(matches(b"B?S", b"BXS") && matches(b"BX?", b"BX"));
    }

    #[test]
    fn files_on_a_card_come_and_go() {
        let mut card = Card::new();
        let first = card.create(b"ONE", 2).unwrap();
        let second = card.create(b"TWO", 13).unwrap();
        assert_eq!((first, second), (1, 3));
        assert!(card.create(b"THREE", 1).is_none());
        assert_eq!(card.chain(second).len(), 13);
        assert_eq!(card.sector_of(first, 0x2080), Some(2 * 64 + 1));
        assert_eq!(card.sector_of(first, 0x4000), None);
        assert_eq!(card.find(b"T*", 1, block::FIRST), Some(3));
        card.set_deleted(first, true);
        assert_eq!(card.find(b"ONE", 1, block::FIRST), None);
        card.set_deleted(first, false);
        assert_eq!(card.length(first), 0x4000);
        // A ring of blocks ends, too.
        card.change_frame(2, |frame| frame[8..10].fill(0));
        assert_eq!(card.chain(first), [1, 2]);
        for block in 1..=15 {
            let frame = card.sector(block);
            assert_eq!(frame.iter().fold(0, |sum, byte| sum ^ byte), 0);
        }
    }
}

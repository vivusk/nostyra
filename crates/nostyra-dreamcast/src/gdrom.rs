//! The disc drive, as programs use it through the BIOS: one command at a time, which takes
//! its time. A few registers answer those who look at the drive themselves.

use disc_image::SECTOR_DATA_BYTES;
use nostyra_core_kit::state_fields;

use crate::asic::normal;
use crate::bus::{Bus, Event, CLOCK};
use crate::disc::Discs;
use crate::memory::Memory;

mod command {
    pub const READ: u32 = 16;
    pub const READ_DMA: u32 = 17;
    pub const TOC: u32 = 18;
    pub const TOC_2: u32 = 19;
    pub const INIT: u32 = 24;
    pub const STREAM_DMA: u32 = 28;
    pub const STREAM: u32 = 29;
    pub const POSITION: u32 = 34;
    pub const SESSION: u32 = 35;
    pub const STATUS: u32 = 36;
    pub const VERSION: u32 = 40;
}

/// What the BIOS says about a command.
pub mod progress {
    pub const NONE: u32 = 0;
    pub const RUNNING: u32 = 1;
    pub const DONE: u32 = 2;
    pub const STREAMING: u32 = 3;
    pub const FAILED: u32 = u32::MAX;
}

/// Half cycles that the drive needs to turn to another place, and to read a sector.
const SEEK: u64 = CLOCK / 10;
const SECTOR: u64 = CLOCK / 800;
const SHORT: u64 = CLOCK / 5000;

#[derive(Default)]
pub struct GdRom {
    pub discs: Discs,
    /// The number of the last command, and what became of it.
    pub request: u32,
    pub progress: u32,
    /// Error and the bytes that have arrived.
    pub results: [u32; 4],
    command: u32,
    parameters: [u32; 4],
    is_waiting: bool,
    /// Where the head is.
    position: u32,
    /// What a stream still has to give, in bytes.
    stream: [u32; 2],
}
state_fields!(GdRom: request, progress, results, command, parameters, is_waiting, position,
    stream);

impl Bus {
    pub fn read_drive(&mut self, offset: u32) -> u32 {
        match offset {
            // Status: ready, nothing to say.
            0x18 | 0x9C => 0x50,
            // Which part of a sector would come next, and the kind of the disc.
            0x84 => 3,
            0x8C => self.disc_kind() | 2,
            _ => {
                self.unknown("read", 0x005F_7000 + offset, 4);
                0
            }
        }
    }

    pub fn write_drive(&mut self, _memory: Memory<'_>, offset: u32, _value: u32) {
        self.unknown("write", 0x005F_7000 + offset, 4);
    }

    pub fn disc_kind(&mut self) -> u32 {
        match self.drive.discs.disc() {
            Some(disc) if disc.is_gd() => 0x80,
            Some(_) => 0x20,
            None => 0,
        }
    }

    /// Takes a command. Gives its number, or 0 if there is one already.
    pub fn request_drive(&mut self, command: u32, parameters: [u32; 4]) -> u32 {
        let drive = &mut self.drive;
        if drive.is_waiting || matches!(drive.progress, progress::RUNNING | progress::STREAMING) {
            return 0;
        }
        drive.request = drive.request.wrapping_add(1).max(1);
        drive.command = command;
        drive.parameters = parameters;
        drive.results = [0; 4];
        drive.progress = progress::RUNNING;
        drive.is_waiting = true;
        let request = drive.request;
        self.messages
            .note(|| format!("drive: command {command} {parameters:X?}"));
        request
    }

    /// The program lets the BIOS work: a waiting command begins.
    pub fn serve_drive(&mut self) {
        if !std::mem::take(&mut self.drive.is_waiting) {
            return;
        }
        let [first, count, ..] = self.drive.parameters;
        let time = match self.drive.command {
            command::READ | command::READ_DMA | command::STREAM | command::STREAM_DMA => {
                let seek = if first == self.drive.position {
                    0
                } else {
                    SEEK
                };
                seek + u64::from(count.min(0x10_0000)) * SECTOR
            }
            command::INIT => SEEK,
            _ => SHORT,
        };
        self.schedule(Event::Drive, self.now + time);
    }

    pub fn stop_drive(&mut self) {
        self.drive.is_waiting = false;
        self.drive.progress = progress::NONE;
        self.due[Event::Drive as usize] = u64::MAX;
    }

    /// A command is done, all at once.
    pub fn drive_event(&mut self, mut memory: Memory<'_>, _time: u64) {
        let [first, count, target, _] = self.drive.parameters;
        self.drive.progress = progress::DONE;
        match self.drive.command {
            command::READ | command::READ_DMA => {
                let size = count.min(0x2000) * SECTOR_DATA_BYTES as u32;
                self.copy_sectors(&mut memory, first, 0, size, target);
                self.drive.position = first.wrapping_add(count);
                self.drive.results[2] = size;
                if self.drive.command == command::READ_DMA {
                    self.interrupt(normal::DRIVE_DMA);
                }
            }
            command::STREAM | command::STREAM_DMA => {
                self.drive.progress = progress::STREAMING;
                self.drive.stream = [0, count.min(0x10_0000) * SECTOR_DATA_BYTES as u32];
                self.drive.position = first.wrapping_add(count);
            }
            command::TOC | command::TOC_2 => {
                let contents = self.contents(first);
                self.give(&mut memory, count, &contents);
            }
            command::SESSION => {
                self.give(&mut memory, first.max(count), &[0; 2]);
            }
            command::POSITION => self.give(&mut memory, target, &[0x0000_1500, 0, 0, 0]),
            command::STATUS => {
                let [status, track, position, index] = self.drive.parameters;
                let at = self.drive.position;
                for (place, value) in [(status, 2), (track, 1), (position, at), (index, 1)] {
                    self.give(&mut memory, place, &[value]);
                }
            }
            command::VERSION => {
                let text = *b"GDC Version 1.10 1999-03-31 \0\0\0\0";
                let words = text
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| u32::from_le_bytes(*b));
                self.give(&mut memory, first, &words.collect::<Vec<_>>());
            }
            _ => {}
        }
    }

    fn give(&mut self, memory: &mut Memory<'_>, target: u32, words: &[u32]) {
        if target == 0 {
            return;
        }
        let mut has_changed = false;
        for (at, word) in (target..).step_by(4).zip(words) {
            has_changed |= memory.write32(at, *word);
        }
        self.code_changed(has_changed);
    }

    /// Copies `size` bytes from byte `skip` behind a sector on.
    fn copy_sectors(
        &mut self,
        memory: &mut Memory<'_>,
        first: u32,
        skip: u32,
        size: u32,
        target: u32,
    ) {
        let mut done = 0;
        while done < size {
            let at = skip + done;
            let frame = (first & 0x00FF_FFFF) + at / SECTOR_DATA_BYTES as u32;
            let offset = at as usize % SECTOR_DATA_BYTES;
            let part = (SECTOR_DATA_BYTES - offset).min((size - done) as usize);
            let sector = self.drive.discs.disc().and_then(|disc| disc.read(frame));
            let Some(sector) = sector else {
                self.drive.progress = progress::FAILED;
                self.drive.results[0] = 2;
                self.messages
                    .note(|| format!("drive: sector {frame} cannot be read"));
                return;
            };
            let target = target.wrapping_add(done);
            let has_changed = memory.write(target, &sector[offset..offset + part]);
            self.code_changed(has_changed);
            done += part as u32;
        }
    }

    /// The next part of a stream. False if there is none.
    pub fn take_stream(&mut self, mut memory: Memory<'_>, target: u32, size: u32) -> bool {
        let [done, all] = self.drive.stream;
        if self.drive.progress != progress::STREAMING || size > all.saturating_sub(done) {
            return false;
        }
        let first = self.drive.parameters[0];
        self.copy_sectors(&mut memory, first, done, size, target);
        self.drive.stream[0] = done + size;
        self.drive.results[2] = done + size;
        self.interrupt(normal::DRIVE_DMA);
        if self.drive.stream[0] == all && self.drive.progress == progress::STREAMING {
            self.drive.progress = progress::DONE;
        }
        true
    }

    /// Tracks of one area: 99 entries, the first and the last one, and the end.
    fn contents(&mut self, area: u32) -> [u32; 102] {
        let mut contents = [u32::MAX; 102];
        let Some(disc) = self.drive.discs.disc() else {
            return contents;
        };
        let is_gd = disc.is_gd();
        let start = disc.start;
        let tracks: Vec<_> = disc
            .image
            .tracks()
            .iter()
            .filter(|track| !is_gd || (track.start >= start) == (area == 1))
            .collect();
        let kind = |is_data: bool| if is_data { 0x4100_0000 } else { 0x0100_0000 };
        for track in &tracks {
            contents[usize::from(track.number) - 1] = kind(track.is_data) | track.start;
        }
        if let (Some(first), Some(last)) = (tracks.first(), tracks.last()) {
            contents[99] = kind(first.is_data) | u32::from(first.number) << 16;
            contents[100] = kind(last.is_data) | u32::from(last.number) << 16;
            let end = if is_gd && area == 0 {
                13_085
            } else {
                disc.image.lead_out()
            };
            contents[101] = kind(last.is_data) | end;
        }
        contents
    }
}

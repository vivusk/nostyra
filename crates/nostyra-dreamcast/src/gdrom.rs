//! The disc drive, as programs use it through the BIOS: one command at a time, which takes
//! its time. A few registers answer those who look at the drive themselves.

use disc_image::SECTOR_DATA_BYTES;
use nostyra_core_kit::state_fields;

use crate::asic::normal;
use crate::bus::{Bus, Event, CLOCK};
use crate::disc::Discs;
use crate::memory::Memory;
use crate::music::{status, Player};
use crate::tray::trouble;

mod command {
    pub const READ: u32 = 16;
    pub const READ_DMA: u32 = 17;
    pub const TOC: u32 = 18;
    pub const TOC_2: u32 = 19;
    pub const PLAY_TRACKS: u32 = 20;
    pub const PLAY_SECTORS: u32 = 21;
    pub const PAUSE: u32 = 22;
    pub const RELEASE: u32 = 23;
    pub const INIT: u32 = 24;
    pub const SEEK: u32 = 27;
    pub const STREAM_DMA: u32 = 28;
    pub const STREAM: u32 = 29;
    pub const STOP: u32 = 33;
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
/// Which of the results says that a transfer is under way. Libraries end it early only then;
/// else they wait for its end, and forget that there was one.
const IS_MOVING: usize = 3;

#[derive(Default)]
pub struct GdRom {
    pub discs: Discs,
    /// The number of the last command, and what became of it.
    pub request: u32,
    pub progress: u32,
    /// Error, details, the bytes that have arrived, and whether there are more on their way.
    pub results: [u32; 4],
    command: u32,
    parameters: [u32; 4],
    is_waiting: bool,
    /// Where the head is.
    position: u32,
    /// What a stream still has to give, in bytes.
    stream: [u32; 2],
    pub player: Player,
    /// Nobody has been told yet that the drive was open.
    pub was_open: bool,
    /// The disc in the drive could not be started. The menu waits for another one.
    pub is_refused: bool,
}
state_fields!(GdRom: request, progress, results, command, parameters, is_waiting, position,
    stream, player, was_open, is_refused);

impl Bus {
    pub fn read_drive(&mut self, offset: u32) -> u32 {
        match offset {
            // Status: ready, nothing to say.
            0x18 | 0x9C => 0x50,
            // Which part of a sector would come next, and the kind of the disc.
            0x84 => 3,
            0x8C => self.disc_kind() | self.drive_status(),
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

    /// Takes a command. Gives its number, or 0 if there is one already. One that is done counts
    /// until its program has asked how it went: libraries remember a single number for all who
    /// use the drive. Whoever wants something in between tries until this gives a number, and
    /// would take the news from the one who waits for them.
    pub fn request_drive(&mut self, command: u32, parameters: [u32; 4]) -> u32 {
        let drive = &mut self.drive;
        if drive.progress != progress::NONE {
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
                self.drive.results[IS_MOVING] = 1;
                let seek = if first == self.drive.position {
                    0
                } else {
                    SEEK
                };
                seek + u64::from(count.min(0x10_0000)) * SECTOR
            }
            command::INIT | command::SEEK | command::PLAY_TRACKS | command::PLAY_SECTORS => SEEK,
            _ => SHORT,
        };
        self.schedule(Event::Drive, self.now + time);
    }

    /// The program does not want to wait for the end of a command. It has one all the same,
    /// which is told as any other.
    pub fn abort_drive(&mut self, request: u32) {
        let is_busy = matches!(self.drive.progress, progress::RUNNING | progress::STREAMING);
        if is_busy && request == self.drive.request {
            self.stop_drive();
            self.drive.progress = progress::DONE;
            self.drive.results[IS_MOVING] = 0;
        }
    }

    /// Forgets all commands.
    pub fn stop_drive(&mut self) {
        self.drive.is_waiting = false;
        self.drive.progress = progress::NONE;
        self.due[Event::Drive as usize] = u64::MAX;
    }

    /// A command is done, all at once.
    pub fn drive_event(&mut self, mut memory: Memory<'_>, _time: u64) {
        let [first, count, target, _] = self.drive.parameters;
        self.drive.progress = progress::DONE;
        self.drive.results[IS_MOVING] = 0;
        if matches!(
            self.drive.command,
            command::READ
                | command::READ_DMA
                | command::STREAM
                | command::STREAM_DMA
                | command::INIT
                | command::SEEK
                | command::STOP
        ) {
            // The head goes elsewhere.
            self.stop_music(status::NONE);
        }
        let is_about_drive = matches!(
            self.drive.command,
            command::STOP | command::STATUS | command::VERSION
        );
        if !is_about_drive && !self.finds_disc() {
            return;
        }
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
            command::PLAY_TRACKS => self.play_tracks(first, count, target),
            command::PLAY_SECTORS => self.play_music(first, count, target),
            command::PAUSE => self.pause_music(),
            command::RELEASE => self.release_music(),
            command::SEEK => self.drive.position = first,
            command::POSITION => {
                let answer = self.place_of_music(first);
                let size = answer.len().min(count as usize);
                self.give_bytes(&mut memory, target, &answer[..size]);
            }
            command::STATUS => {
                let kind = self.drive_status();
                let at = self.head_position();
                let track = self.track_of(at).map_or(1, |(track, _)| track);
                for (place, value) in self.drive.parameters.into_iter().zip([kind, track, at, 1]) {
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

    /// What the drive does: it plays music, or waits in its middle, or just stands ready. Or
    /// it is open, or empty.
    pub fn drive_status(&self) -> u32 {
        let discs = &self.drive.discs;
        match self.drive.player.status {
            _ if discs.is_out => 6,
            _ if discs.list.is_empty() => 7,
            status::PLAYS => 3,
            status::PAUSED => 1,
            _ => 2,
        }
    }

    fn head_position(&self) -> u32 {
        match self.drive.player.status {
            status::PLAYS | status::PAUSED => self.drive.player.heard,
            _ => self.drive.position,
        }
    }

    /// Number and first sector of the track that a sector belongs to.
    fn track_of(&mut self, frame: u32) -> Option<(u32, u32)> {
        let disc = self.drive.discs.disc()?;
        let track = disc.image.track_at(frame);
        Some((track.number.into(), track.start))
    }

    /// The part of a disc that is not data says where the head is. `format` 1 is just that;
    /// for the others, all of that part is wanted: here only its first bytes are not 0.
    fn place_of_music(&mut self, format: u32) -> Vec<u8> {
        let at = self.head_position();
        let size = if format == 1 { 14 } else { 100 };
        let mut answer = vec![0; size];
        answer[1] = self.drive.player.status as u8;
        answer[3] = size as u8;
        if let (1, Some((track, start))) = (format, self.track_of(at)) {
            let [_, a, b, c] = at.saturating_sub(start).to_be_bytes();
            let [_, d, e, f] = at.to_be_bytes();
            answer[4..].copy_from_slice(&[1, track as u8, 1, a, b, c, 0, d, e, f]);
        }
        answer
    }

    fn give_bytes(&mut self, memory: &mut Memory<'_>, target: u32, bytes: &[u8]) {
        if target != 0 {
            let has_changed = memory.write(target, bytes);
            self.code_changed(has_changed);
        }
    }

    fn give(&mut self, memory: &mut Memory<'_>, target: u32, words: &[u32]) {
        if target == 0 {
            return;
        }
        let mut has_changed = false;
        let mut at = target;
        for word in words {
            has_changed |= memory.write32(at, *word);
            at = at.wrapping_add(4);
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
                self.drive.results[0] = trouble::NO_DISC;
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

#[cfg(test)]
#[path = "drive_tests.rs"]
mod tests;

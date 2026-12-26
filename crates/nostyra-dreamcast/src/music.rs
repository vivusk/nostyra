//! Music that the drive plays from audio tracks. It goes straight to the sound chip, one
//! sector of the disc at a time, a seventy-fifth of a second.
//!
//! Each sector arrives before the one ahead of it has ended. So the chip can play up to any
//! moment without asking for the disc, and a state holds all that is on its way.

use disc_image::cd_image::RAW_BYTES;
use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::aica::{sample_at, time_of};
use crate::bus::{Bus, Event};
use crate::memory::zeroed;

/// Samples in a sector: 44,100 a second, 75 sectors.
const SECTOR: usize = RAW_BYTES / 4;
/// The one that is heard, and the next one.
const ROOM: usize = 2 * SECTOR;

/// What the sound chip has of it. A sample's place is its number since the machine was turned
/// on, divided by the size: the rest.
pub struct Stream {
    pub is_on: bool,
    samples: Box<[[i16; 2]; ROOM]>,
}

impl StateItem for Stream {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.item(&mut self.is_on);
        for sample in self.samples.iter_mut() {
            codec.item(sample);
        }
    }
}

impl Stream {
    pub fn new() -> Self {
        Self {
            is_on: false,
            samples: Box::new([[0; 2]; ROOM]),
        }
    }

    pub fn at(&self, sample: u64) -> [i16; 2] {
        self.samples[(sample % ROOM as u64) as usize]
    }

    /// Takes a sector that begins with this sample.
    fn put(&mut self, sample: u64, sector: &[u8; RAW_BYTES]) {
        self.is_on = true;
        for (number, bytes) in (sample..).zip(sector.as_chunks::<4>().0) {
            let [a, b, c, d] = *bytes;
            let place = (number % ROOM as u64) as usize;
            self.samples[place] = [i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])];
        }
    }

    pub fn stop(&mut self) {
        self.is_on = false;
        self.samples.fill([0; 2]);
    }
}

/// What the drive says about its music.
pub mod status {
    pub const PLAYS: u32 = 0x11;
    pub const PAUSED: u32 = 0x12;
    pub const ENDED: u32 = 0x13;
    pub const NONE: u32 = 0x15;
}

/// More than so many repeats have no end.
const LAST_COUNT: u32 = 14;

/// The drive while it plays, or has a place where to go on.
#[derive(Clone, Copy, Debug)]
pub struct Player {
    /// One of [`status`].
    pub status: u32,
    /// First sector, and the one behind the last.
    range: [u32; 2],
    /// The one that the chip gets next, and the one that is heard.
    next: u32,
    pub heard: u32,
    repeats: u32,
    /// Silent sectors since the end.
    after_end: u32,
    /// The sector that the chip got last has begun one of the repeats that are counted.
    has_repeated: bool,
}
state_fields!(Player: status, range, next, heard, repeats, after_end, has_repeated);

impl Default for Player {
    fn default() -> Self {
        Self {
            status: status::NONE,
            range: [0; 2],
            next: 0,
            heard: 0,
            repeats: 0,
            after_end: 0,
            has_repeated: false,
        }
    }
}

impl Player {
    /// The next sector for the chip, or `None` behind the end.
    fn advance(&mut self) -> Option<u32> {
        let [first, end] = self.range;
        self.has_repeated = false;
        if self.next >= end && self.repeats > 0 && first < end {
            self.next = first;
            if self.repeats <= LAST_COUNT {
                self.repeats -= 1;
                self.has_repeated = true;
            }
        }
        if self.next >= end {
            return None;
        }
        self.next += 1;
        Some(self.next - 1)
    }
}

impl Bus {
    /// Plays sectors from the first one to the one before `end`, and all of that again as
    /// often as `repeats` says.
    pub fn play_music(&mut self, first: u32, end: u32, repeats: u32) {
        self.stop_music(status::PLAYS);
        let player = &mut self.drive.player;
        player.range = [first, end];
        (player.next, player.heard) = (first, first);
        player.repeats = repeats & 15;
        player.after_end = 0;
        player.has_repeated = false;
        self.schedule(Event::Music, time_of(sample_at(self.now) + 1));
    }

    /// Plays whole tracks.
    pub fn play_tracks(&mut self, first: u32, last: u32, repeats: u32) {
        let Some(disc) = self.drive.discs.disc() else {
            return;
        };
        let tracks = disc.image.tracks();
        let find = |number: u32| tracks.iter().position(|t| u32::from(t.number) == number);
        let (Some(first), Some(last)) = (find(first), find(last)) else {
            return;
        };
        let end = tracks.get(last + 1).map(|track| track.pregap);
        let end = end.unwrap_or(disc.image.lead_out());
        let start = tracks[first].start;
        self.play_music(start, end, repeats);
    }

    /// Goes on where it was paused.
    pub fn release_music(&mut self) {
        if self.drive.player.status == status::PAUSED {
            self.drive.player.status = status::PLAYS;
            self.schedule(Event::Music, time_of(sample_at(self.now) + 1));
        }
    }

    pub fn pause_music(&mut self) {
        if self.drive.player.status == status::PLAYS {
            self.stop_music(status::PAUSED);
            // The chip forgets the sector that nobody has heard yet.
            let player = &mut self.drive.player;
            player.next = player.heard;
            player.after_end = 0;
            player.repeats += u32::from(std::mem::take(&mut player.has_repeated));
        }
    }

    /// Silence from now on.
    pub fn stop_music(&mut self, status: u32) {
        self.due[Event::Music as usize] = u64::MAX;
        self.drive.player.status = status;
        self.aica.finish(self.now);
        self.aica.chip.stop_music();
    }

    /// A sector has begun: the chip needs the one behind it.
    pub fn music_event(&mut self, time: u64) {
        let sample = sample_at(time);
        self.aica.finish(time);
        let player = &mut self.drive.player;
        let last = player.next.saturating_sub(1);
        if self.aica.chip.music.is_on && player.after_end == 0 {
            player.heard = last;
        }
        let mut sector = zeroed!(u8, RAW_BYTES);
        match player.advance() {
            Some(frame) => {
                if let Some(disc) = self.drive.discs.disc() {
                    // What cannot be read is silent, and so is data.
                    let is_data = disc.image.track_at(frame).is_data;
                    if is_data || disc.image.read_raw(frame, &mut sector).is_err() {
                        sector.fill(0);
                    }
                }
            }
            None => player.after_end = player.after_end.saturating_add(1),
        }
        if self.drive.player.after_end >= 2 {
            return self.stop_music(status::ENDED);
        }
        self.aica.chip.music.put(sample + SECTOR as u64, &sector);
        self.schedule(Event::Music, time_of(sample + SECTOR as u64));
    }
}

#[cfg(test)]
#[path = "music_tests.rs"]
mod tests;

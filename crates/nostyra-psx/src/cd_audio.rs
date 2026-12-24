//! Sound from the disc: songs, and compressed sound between the data. The drive puts whole
//! sectors in, and the SPU takes a sample out every 1/44100 second.

use nostyra_core_kit::state_fields;

use crate::disc_sound::expand;
use crate::memory::zeroed;
use crate::sound_tables::ZIGZAG;

/// How many pairs of samples can wait: two sectors of the longest kind.
const ROOM: usize = 0x2000;
/// Pairs that the change of the sample rate looks back on.
const RECENT: usize = 32;

/// How often each pair counts at 37800 Hz. 0: these are songs, at 44100 Hz.
mod pace {
    pub const SONG: u8 = 0;
    pub const FAST: u8 = 1;
    pub const SLOW: u8 = 2;
}

pub struct CdAudio {
    /// Left and right in turn, going round.
    waiting: Box<[u16; 2 * ROOM]>,
    first: u32,
    count: u32,
    pace: u8,
    /// The last samples of each side, going round, and where the next ones go.
    recent: [[i16; RECENT]; 2],
    at: u8,
    /// Which of the seven samples that come from six is next.
    phase: u8,
    /// The sample that is heard comes from a sector, and not from the silence behind it.
    is_playing: bool,
    /// Everything recent is silent.
    is_quiet: bool,
    /// The last two samples of each side, for the compression.
    before: [[i16; 2]; 2],
    /// The drive's own volume, 0x80 for no change: left to left, left to right, right to
    /// right, right to left.
    pub volume: [u8; 4],
    pub mutes_compressed: bool,
}
state_fields!(CdAudio:
    first, count, pace, recent, at, phase, is_playing, is_quiet, before, volume, mutes_compressed,
);

impl CdAudio {
    pub fn new() -> Self {
        Self {
            waiting: zeroed(),
            first: 0,
            count: 0,
            pace: pace::SONG,
            recent: [[0; RECENT]; 2],
            at: 0,
            phase: 0,
            is_playing: false,
            is_quiet: true,
            before: [[0; 2]; 2],
            volume: [0x80, 0, 0x80, 0],
            mutes_compressed: false,
        }
    }

    /// The samples that wait, for save states.
    pub fn waiting(&mut self) -> &mut [u16] {
        &mut self.waiting[..]
    }

    pub fn repair(&mut self) {
        self.first %= ROOM as u32;
        self.count = self.count.min(ROOM as u32);
        self.at %= RECENT as u8;
        self.phase %= 7;
    }

    /// Whether compressed sound is playing.
    pub fn is_decoding(&self) -> bool {
        self.pace != pace::SONG && (self.count > 0 || self.is_playing)
    }

    #[cfg(test)]
    pub fn has_samples(&self) -> bool {
        self.count > 0
    }

    fn change_pace(&mut self, pace: u8) {
        if pace != self.pace {
            self.pace = pace;
            self.empty();
        }
    }

    fn empty(&mut self) {
        self.count = 0;
        self.phase = 0;
        self.is_playing = false;
    }

    /// Stops compressed sound. Songs do not come through the decoder.
    pub fn stop_compressed(&mut self) {
        if self.pace != pace::SONG {
            self.empty();
        }
    }

    fn push(&mut self, left: i16, right: i16) {
        if self.count < ROOM as u32 {
            let at = (self.first + self.count) as usize % ROOM * 2;
            self.waiting[at] = left as u16;
            self.waiting[at + 1] = right as u16;
            self.count += 1;
        }
    }

    fn pull(&mut self) -> Option<[i16; 2]> {
        if self.count == 0 {
            return None;
        }
        let at = self.first as usize % ROOM * 2;
        self.first = (self.first + 1) % ROOM as u32;
        self.count -= 1;
        Some([self.waiting[at] as i16, self.waiting[at + 1] as i16])
    }

    /// A sector of a song. At double speed every other sample is left out.
    pub fn push_song(&mut self, sector: &[u8], is_double_speed: bool) {
        self.change_pace(pace::SONG);
        let step = 1 + usize::from(is_double_speed);
        for bytes in sector.as_chunks::<4>().0.iter().step_by(step) {
            let [a, b, c, d] = *bytes;
            self.push(i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d]));
        }
    }

    /// A sector with compressed sound: the subheader's last byte, and what follows it.
    pub fn push_compressed(&mut self, coding: u8, content: &[u8]) {
        let is_stereo = coding & 3 == 1;
        self.change_pace(if coding & 0xC == 4 {
            pace::SLOW
        } else {
            pace::FAST
        });
        let mut before = self.before;
        for group in content.as_chunks::<128>().0.iter().take(18) {
            let is_wide = coding & 0x30 == 0x10;
            let units = if is_wide { 4 } else { 8 };
            for unit in (0..units).step_by(2) {
                if is_stereo {
                    let left = expand(group, unit, is_wide, &mut before[0]);
                    let right = expand(group, unit + 1, is_wide, &mut before[1]);
                    for (left, right) in left.into_iter().zip(right) {
                        self.push(left, right);
                    }
                } else {
                    for unit in [unit, unit + 1] {
                        for sample in expand(group, unit, is_wide, &mut before[0]) {
                            self.push(sample, sample);
                        }
                    }
                }
            }
        }
        self.before = before;
    }

    /// The next sample for each side.
    #[inline]
    pub fn next(&mut self) -> [i16; 2] {
        let [left, right] = self.unmixed().map(i32::from);
        if self.mutes_compressed && self.pace != pace::SONG {
            return [0; 2];
        }
        let [ll, lr, rr, rl] = self.volume.map(i32::from);
        [left * ll + right * rl, left * lr + right * rr]
            .map(|sum| (sum >> 7).clamp(-0x8000, 0x7FFF) as i16)
    }

    #[inline]
    fn unmixed(&mut self) -> [i16; 2] {
        if self.pace == pace::SONG {
            return self.pull().unwrap_or_default();
        }
        if self.phase == 0 {
            self.is_playing = self.count > 0;
        }
        if self.count == 0 && self.is_quiet {
            self.phase = 0;
            return [0; 2];
        }
        if self.phase == 0 {
            self.take_six();
        }
        let weights = &ZIGZAG[usize::from(self.phase % 7)];
        self.phase = (self.phase + 1) % 7;
        let newest = usize::from(self.at) + RECENT - 1;
        [0, 1].map(|side| {
            let recent = &self.recent[side];
            let sum: i32 = weights
                .iter()
                .enumerate()
                .map(|(i, &weight)| i32::from(weight) * i32::from(recent[(newest - i) % RECENT]))
                .sum();
            (sum >> 15).clamp(-0x8000, 0x7FFF) as i16
        })
    }

    fn take_six(&mut self) {
        let times = if self.pace == pace::SLOW { 2 } else { 1 };
        for _ in 0..6 / times {
            let pair = self.pull().unwrap_or_default();
            for _ in 0..times {
                let at = usize::from(self.at) % RECENT;
                self.recent[0][at] = pair[0];
                self.recent[1][at] = pair[1];
                self.at = (self.at + 1) % RECENT as u8;
            }
        }
        self.is_quiet = self.recent == [[0; RECENT]; 2];
    }
}

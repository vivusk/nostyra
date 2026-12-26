//! Sound: the channels that programs play their samples on. What functions say to wrong calls
//! is what PPSSPP said to a program of our own.

use super::{errors, Channel};
use crate::clock::SECOND;
use crate::console::Console;
use crate::speaker::{number, RATE};

/// The channel that programs mix for themselves.
const WHOLE: usize = 8;
/// Volumes are fractions of this.
const LOUDEST: u32 = 0x8000;
const STEREO: u32 = 0;
const MONO: u32 = 0x10;
/// What the ninth channel can be asked for.
const RATES: [u32; 9] = [
    48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
];

impl Console {
    /// Gives a channel something to play. Waits as long as it is still busy with what it got
    /// before. A volume below 0 leaves that of the channel as it is.
    fn play(&mut self, number: usize, volume: [u32; 2], from: u32, waits: bool) -> u32 {
        let clock = self.clock;
        if volume.iter().any(|&volume| volume as i32 > 0xFFFF) {
            return errors::BAD_SOUND_VOLUME;
        }
        let Some(channel) = self.kernel.channels.get_mut(number) else {
            return errors::BAD_CHANNEL;
        };
        if !channel.is_reserved {
            return errors::SILENT_CHANNEL;
        }
        let is_busy = channel.free_at > clock;
        if is_busy && !waits {
            return errors::BUSY_CHANNEL;
        }
        channel.set_volume(volume);
        let begins = channel.free_at.max(clock);
        // Without samples it only waits for the last ones.
        if from != 0 {
            channel.free_at = begins + channel.duration();
            let channel = *channel;
            self.send(&channel, from, begins);
        }
        let length = self.kernel.channels[number].length;
        if is_busy {
            self.delay(begins.saturating_sub(self.clock), length);
        }
        length
    }

    /// Lets the speaker have what a channel plays.
    fn send(&mut self, channel: &Channel, from: u32, begins: u64) {
        let sides = if channel.format == MONO { 1 } else { 2 };
        let length = channel.length as usize;
        let bytes = self.read_bytes(from, 2 * sides * length);
        let sample = |i: usize, side: usize| {
            let at = 2 * (sides * i.min(length - 1) + side % sides);
            i64::from(i16::from_le_bytes([bytes[at], bytes[at + 1]]))
        };
        let volume = channel.volume.map(i64::from);
        let rate = u64::from(channel.rate.max(1));
        // Up to where the next piece begins, whatever the rate is.
        let count = number(begins + channel.duration()) - number(begins);
        let count = if length == 0 { 0 } else { count };
        let pairs = (0..count).map(|i| {
            // Between two of the samples, if they come at another rate.
            let place = i * rate;
            let (at, part) = ((place / RATE) as usize, (place % RATE) as i64);
            [0, 1].map(|side| {
                let (now, next) = (sample(at, side), sample(at + 1, side));
                let value = now + (next - now) * part / RATE as i64;
                (value * volume[side] / i64::from(LOUDEST)) as i32
            })
        });
        self.speaker.play(begins, pairs);
        self.spend((2 * sides * length) as u32);
    }
}

impl Channel {
    fn new(length: u32, format: u32, rate: u32) -> Self {
        Self {
            is_reserved: true,
            length,
            format,
            rate,
            volume: [LOUDEST; 2],
            free_at: 0,
        }
    }

    fn duration(&self) -> u64 {
        u64::from(self.length) * SECOND / u64::from(self.rate.max(1))
    }

    fn set_volume(&mut self, volume: [u32; 2]) {
        for (mine, wanted) in self.volume.iter_mut().zip(volume) {
            if wanted as i32 >= 0 {
                *mine = wanted.min(LOUDEST);
            }
        }
    }
}

/// Whether a channel can play so many samples at once.
fn is_length(length: u32) -> bool {
    (64..=65_472).contains(&length) && length.is_multiple_of(64)
}

pub fn reserve(c: &mut Console) -> u32 {
    let (wanted, length, format) = (c.a(0), c.a(1), c.a(2));
    let channels = &c.kernel.channels[..WHOLE];
    let number = if wanted as i32 >= 0 {
        let wanted = wanted as usize;
        if channels
            .get(wanted)
            .is_none_or(|channel| channel.is_reserved)
        {
            return errors::BAD_CHANNEL;
        }
        wanted
    } else {
        let free = channels.iter().rposition(|channel| !channel.is_reserved);
        let Some(free) = free else {
            return errors::NO_CHANNEL;
        };
        free
    };
    if !is_length(length) {
        return errors::BAD_SOUND_LENGTH;
    }
    if ![STEREO, MONO].contains(&format) {
        return errors::BAD_SOUND_FORMAT;
    }
    c.kernel.channels[number] = Channel::new(length, format, RATE as u32);
    number as u32
}

/// A microphone in a silent room: what it writes, one number of 16 bits for each sample. The
/// result is how long that takes.
fn write_silence(c: &mut Console) -> Result<u64, u32> {
    let (count, rate, to) = (c.a(0), c.a(1), c.a(2));
    if count == 0 || !count.is_multiple_of(64) {
        return Err(errors::BAD_SOUND_LENGTH);
    }
    if ![44_100, 22_050, 11_025].contains(&rate) {
        return Err(errors::BAD_SOUND_RATE);
    }
    if to != 0 {
        let bytes = c.room(to, count.saturating_mul(2));
        c.fill(to, bytes, 0);
        c.spend(bytes);
    }
    Ok(u64::from(count) * SECOND / u64::from(rate))
}

pub fn record(c: &mut Console) -> u32 {
    match write_silence(c) {
        Ok(_) if c.a(2) == 0 => 0,
        Ok(_) => c.a(0),
        Err(error) => error,
    }
}

/// Returns when all of it would have been heard.
pub fn record_and_wait(c: &mut Console) -> u32 {
    match write_silence(c) {
        Ok(_) if c.a(2) == 0 => u32::MAX,
        Ok(time) => c.delay(time, c.a(0)),
        Err(error) => error,
    }
}

pub fn release(c: &mut Console) -> u32 {
    let number = c.a(0) as usize;
    match c.kernel.channels.get_mut(number) {
        Some(channel) if channel.is_reserved => {
            *channel = Channel::default();
            0
        }
        Some(_) => errors::FREE_CHANNEL,
        None => errors::BAD_CHANNEL,
    }
}

pub fn set_length(c: &mut Console) -> u32 {
    let (number, length) = (c.a(0) as usize, c.a(1));
    if !is_length(length) {
        return errors::BAD_SOUND_LENGTH;
    }
    match c.kernel.channels.get_mut(number) {
        Some(channel) if channel.is_reserved => {
            channel.length = length;
            0
        }
        Some(_) => errors::SILENT_CHANNEL,
        None => errors::BAD_CHANNEL,
    }
}

pub fn set_format(c: &mut Console) -> u32 {
    let (number, format) = (c.a(0) as usize, c.a(1));
    if ![STEREO, MONO].contains(&format) {
        return errors::BAD_SOUND_FORMAT;
    }
    match c.kernel.channels.get_mut(number) {
        Some(channel) if channel.is_reserved => {
            channel.format = format;
            0
        }
        Some(_) => errors::FREE_CHANNEL,
        None => errors::BAD_CHANNEL,
    }
}

pub fn set_volume(c: &mut Console) -> u32 {
    let (number, volume) = (c.a(0) as usize, [c.a(1), c.a(2)]);
    match c.kernel.channels.get_mut(number) {
        Some(channel) => {
            channel.set_volume(volume);
            0
        }
        None => errors::BAD_CHANNEL,
    }
}

pub fn output(c: &mut Console) -> u32 {
    c.play(c.a(0) as usize, [c.a(1); 2], c.a(2), false)
}

pub fn output_and_wait(c: &mut Console) -> u32 {
    c.play(c.a(0) as usize, [c.a(1); 2], c.a(2), true)
}

pub fn output_sides(c: &mut Console) -> u32 {
    c.play(c.a(0) as usize, [c.a(1), c.a(2)], c.a(3), false)
}

pub fn output_sides_and_wait(c: &mut Console) -> u32 {
    c.play(c.a(0) as usize, [c.a(1), c.a(2)], c.a(3), true)
}

fn rest(c: &Console, number: usize) -> u32 {
    let Some(channel) = c.kernel.channels.get(number) else {
        return errors::BAD_CHANNEL;
    };
    let left = channel.free_at.saturating_sub(c.clock);
    (left / (SECOND / u64::from(channel.rate.max(1)))) as u32
}

pub fn channel_rest(c: &mut Console) -> u32 {
    rest(c, c.a(0) as usize)
}

/// Whether the ninth channel can play so many samples at once.
fn is_whole_length(length: u32) -> bool {
    (17..=4111).contains(&length)
}

fn take_whole(c: &mut Console, rate: u32) -> u32 {
    let length = c.a(0);
    if !is_whole_length(length) {
        return errors::ILLEGAL_VALUE;
    }
    if !RATES.contains(&rate) {
        return errors::BAD_SOUND_RATE;
    }
    if c.kernel.channels[WHOLE].is_reserved {
        return errors::TAKEN_CHANNEL;
    }
    c.kernel.channels[WHOLE] = Channel::new(length, STEREO, rate);
    0
}

pub fn reserve_whole(c: &mut Console) -> u32 {
    take_whole(c, RATE as u32)
}

/// With another rate than that of the console, if it is not 0.
pub fn reserve_with_rate(c: &mut Console) -> u32 {
    match (c.a(2), c.a(1)) {
        (2, 0) => take_whole(c, RATE as u32),
        (2, rate) => take_whole(c, rate),
        (4, _) => errors::NOT_SUPPORTED,
        _ => errors::ILLEGAL_VALUE,
    }
}

/// The ninth channel, if the program has it.
fn whole(c: &mut Console) -> Option<&mut Channel> {
    Some(&mut c.kernel.channels[WHOLE]).filter(|channel| channel.is_reserved)
}

pub fn release_whole(c: &mut Console) -> u32 {
    let clock = c.clock;
    match whole(c) {
        Some(channel) if channel.free_at > clock => errors::TAKEN_CHANNEL,
        Some(channel) => {
            *channel = Channel::default();
            0
        }
        None => errors::FREE_CHANNEL,
    }
}

pub fn set_whole_length(c: &mut Console) -> u32 {
    let length = c.a(0);
    let Some(channel) = whole(c) else {
        return errors::FREE_CHANNEL;
    };
    if !is_whole_length(length) {
        return errors::BAD_SOUND_LENGTH;
    }
    channel.length = length;
    0
}

pub fn output_whole(c: &mut Console) -> u32 {
    if whole(c).is_none() {
        return errors::FREE_CHANNEL;
    }
    c.play(WHOLE, [c.a(0); 2], c.a(1), true)
}

pub fn whole_rest(c: &mut Console) -> u32 {
    if whole(c).is_none() {
        return errors::FREE_CHANNEL;
    }
    rest(c, WHOLE)
}

#[cfg(test)]
#[path = "sound_tests.rs"]
mod tests;

//! Sound: the channels that programs play their samples on.

use super::{errors, Channel};
use crate::clock::SECOND;
use crate::console::Console;
use crate::speaker::RATE;

/// The channel that programs mix for themselves.
const WHOLE: usize = 8;
/// Volumes are fractions of this.
const LOUDEST: u32 = 0x8000;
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
        let Some(channel) = self.kernel.channels.get_mut(number) else {
            return errors::BAD_CHANNEL;
        };
        if !channel.is_reserved {
            return errors::BAD_CHANNEL;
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
            self.delay(begins - clock, length);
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
        let count = if length == 0 {
            0
        } else {
            (length as u64 * RATE).div_ceil(rate)
        };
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
    let mut channels = c.kernel.channels[..WHOLE].iter();
    let number = if wanted as i32 >= 0 {
        Some(wanted as usize).filter(|&i| i < WHOLE && !c.kernel.channels[i].is_reserved)
    } else {
        channels.rposition(|channel| !channel.is_reserved)
    };
    let Some(number) = number else {
        return errors::NO_CHANNEL;
    };
    if !is_length(length) {
        return errors::BAD_SOUND_LENGTH;
    }
    c.kernel.channels[number] = Channel::new(length, format, RATE as u32);
    number as u32
}

pub fn release(c: &mut Console) -> u32 {
    let number = c.a(0) as usize;
    match c.kernel.channels.get_mut(number) {
        Some(channel) if channel.is_reserved => {
            *channel = Channel::default();
            0
        }
        _ => errors::BAD_CHANNEL,
    }
}

pub fn set_length(c: &mut Console) -> u32 {
    let (number, length) = (c.a(0) as usize, c.a(1));
    if !is_length(length) {
        return errors::BAD_SOUND_LENGTH;
    }
    match c.kernel.channels.get_mut(number) {
        Some(channel) => {
            channel.length = length;
            0
        }
        None => errors::BAD_CHANNEL,
    }
}

pub fn set_format(c: &mut Console) -> u32 {
    let (number, format) = (c.a(0) as usize, c.a(1));
    match c.kernel.channels.get_mut(number) {
        Some(channel) => {
            channel.format = format;
            0
        }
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

fn take_whole(c: &mut Console, rate: u32) -> u32 {
    let length = c.a(0);
    if c.kernel.channels[WHOLE].is_reserved {
        return 0x8026_8002;
    }
    if !(17..=4111).contains(&length) {
        return errors::BAD_SOUND_LENGTH;
    }
    if !RATES.contains(&rate) {
        return errors::BAD_SOUND_RATE;
    }
    c.kernel.channels[WHOLE] = Channel::new(length, 0, rate);
    0
}

pub fn reserve_whole(c: &mut Console) -> u32 {
    take_whole(c, RATE as u32)
}

/// With another rate than that of the console.
pub fn reserve_with_rate(c: &mut Console) -> u32 {
    take_whole(c, c.a(1))
}

pub fn release_whole(c: &mut Console) -> u32 {
    c.kernel.channels[WHOLE] = Channel::default();
    0
}

pub fn set_whole_length(c: &mut Console) -> u32 {
    c.kernel.channels[WHOLE].length = c.a(0);
    0
}

pub fn output_whole(c: &mut Console) -> u32 {
    c.play(WHOLE, [c.a(0); 2], c.a(1), true)
}

pub fn whole_rest(c: &mut Console) -> u32 {
    rest(c, WHOLE)
}

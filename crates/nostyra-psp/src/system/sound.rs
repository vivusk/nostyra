//! Sound. In this version it only takes the time that it would take: nothing is played yet.

use super::{errors, Channel};
use crate::clock::{samples, SECOND};
use crate::console::Console;

/// The channel that programs mix for themselves.
const WHOLE: usize = 8;

impl Console {
    /// Gives a channel something to play. Waits as long as it is still busy with what it got
    /// before.
    fn play(&mut self, number: usize, waits: bool) -> u32 {
        let clock = self.clock;
        let Some(channel) = self.kernel.channels.get_mut(number) else {
            return errors::BAD_CHANNEL;
        };
        if !channel.is_reserved {
            return errors::BAD_CHANNEL;
        }
        let length = channel.length;
        let duration = samples(length.into());
        let is_busy = channel.free_at > clock;
        if is_busy && !waits {
            return errors::BUSY_CHANNEL;
        }
        let begins = channel.free_at.max(clock);
        channel.free_at = begins + duration;
        if is_busy {
            self.delay(begins - clock, length);
        }
        length
    }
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
    c.kernel.channels[number] = Channel {
        is_reserved: true,
        length,
        format,
        free_at: 0,
    };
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

pub fn output(c: &mut Console) -> u32 {
    c.play(c.a(0) as usize, false)
}

pub fn output_and_wait(c: &mut Console) -> u32 {
    c.play(c.a(0) as usize, true)
}

fn rest(c: &Console, number: usize) -> u32 {
    let Some(channel) = c.kernel.channels.get(number) else {
        return errors::BAD_CHANNEL;
    };
    let left = channel.free_at.saturating_sub(c.clock);
    (left / (SECOND / 44_100)) as u32
}

pub fn channel_rest(c: &mut Console) -> u32 {
    rest(c, c.a(0) as usize)
}

pub fn reserve_whole(c: &mut Console) -> u32 {
    let length = c.a(0);
    if c.kernel.channels[WHOLE].is_reserved {
        return 0x8026_8002;
    }
    c.kernel.channels[WHOLE] = Channel {
        is_reserved: true,
        length,
        ..Channel::default()
    };
    0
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
    c.play(WHOLE, true)
}

pub fn whole_rest(c: &mut Console) -> u32 {
    rest(c, WHOLE)
}

// The mixer with 32 voices, which is a library.

pub fn mix(c: &mut Console) -> u32 {
    // 256 dots of silence, to the left and to the right.
    c.fill(c.a(1), 1024, 0);
    0
}

/// All voices have come to their end.
pub fn voices_ended(_: &mut Console) -> u32 {
    u32::MAX
}

pub fn grain(_: &mut Console) -> u32 {
    256
}

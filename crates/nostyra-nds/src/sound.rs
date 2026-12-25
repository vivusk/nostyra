//! Sound registers. Nothing is mixed yet; programs only see when a sound has ended.

use nostyra_core_kit::state_fields;

const CHANNELS: usize = 16;
const RUNS: u32 = 1 << 31;
const ONE_SHOT: u32 = 2;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Channel {
    control: u32,
    source: u32,
    /// SOUNDxTMR and SOUNDxPNT.
    timer: u16,
    loop_start: u16,
    length: u32,
    started_at: u64,
}

state_fields!(Channel: control, source, timer, loop_start, length, started_at);

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Sound {
    channels: [Channel; CHANNELS],
    /// SOUNDCNT, SOUNDBIAS, the capture controls, and from 0x510 on their places.
    control: u32,
    bias: u32,
    capture: u32,
    captures: [u32; 4],
}

state_fields!(Sound: channels, control, bias, capture, captures);

impl Channel {
    /// How long a sound that does not repeat lasts, in cycles.
    fn duration(&self) -> u64 {
        let words = u64::from(self.length) + u64::from(self.loop_start);
        let samples = match self.control >> 29 & 3 {
            0 => 4 * words,
            1 => 2 * words,
            2 => 8 * words.saturating_sub(1),
            _ => return u64::MAX,
        };
        samples * (0x1_0000 - u64::from(self.timer)) * 4
    }

    fn catch_up(&mut self, now: u64) {
        let ends = self.control & RUNS != 0 && self.control >> 27 & 3 == ONE_SHOT;
        if ends && now.saturating_sub(self.started_at) >= self.duration() {
            self.control &= !RUNS;
        }
    }
}

impl Sound {
    pub fn read(&mut self, offset: u32, now: u64) -> u32 {
        match offset {
            0x400..=0x4FF => {
                let channel = &mut self.channels[(offset >> 4 & 15) as usize];
                channel.catch_up(now);
                // The other registers can only be written.
                if offset & 15 == 0 {
                    channel.control
                } else {
                    0
                }
            }
            0x500 => self.control,
            0x504 => self.bias,
            0x508 => self.capture,
            0x510 | 0x518 => self.captures[(offset >> 2 & 3) as usize],
            _ => 0,
        }
    }

    pub fn write(&mut self, offset: u32, value: u32, mask: u32, now: u64) {
        let put = |target: &mut u32, allowed: u32| {
            *target = (*target & !mask | value & mask) & allowed;
        };
        match offset {
            0x400..=0x4FF => {
                let channel = &mut self.channels[(offset >> 4 & 15) as usize];
                channel.catch_up(now);
                match offset & 15 {
                    0 => {
                        let was_running = channel.control & RUNS != 0;
                        put(&mut channel.control, 0xFF7F_837F);
                        if !was_running && channel.control & RUNS != 0 {
                            channel.started_at = now;
                        }
                    }
                    4 => put(&mut channel.source, 0x07FF_FFFC),
                    8 => {
                        let mut both =
                            u32::from(channel.timer) | u32::from(channel.loop_start) << 16;
                        put(&mut both, u32::MAX);
                        (channel.timer, channel.loop_start) = (both as u16, (both >> 16) as u16);
                    }
                    _ => put(&mut channel.length, 0x3F_FFFF),
                }
            }
            0x500 => put(&mut self.control, 0xBF7F),
            0x504 => put(&mut self.bias, 0x3FF),
            0x508 => put(&mut self.capture, 0x8F8F),
            0x510..=0x51F => put(
                &mut self.captures[(offset >> 2 & 3) as usize],
                0x07FF_FFFC | (3 * (offset >> 2 & 1)),
            ),
            _ => {}
        }
    }
}

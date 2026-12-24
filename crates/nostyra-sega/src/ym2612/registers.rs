//! What writes to the chip do.

use super::*;

/// Registers have the second and third operator the other way round.
const OPERATORS: [usize; 4] = [0, 2, 1, 3];

impl Ym2612 {
    /// `port` is 0 to 3: address and data for each half.
    pub fn write(&mut self, port: u8, value: u8, now: i32, listening: bool) {
        if port & 1 == 0 {
            self.address = u16::from(port & 2) << 7 | u16::from(value);
            return;
        }
        self.busy_until = now + BUSY;
        if self.special_mode == 2 {
            // Channel 3 hears of every overflow of the timer.
            self.run(now, listening);
        }
        match self.address {
            0x24..=0x26 => self.timers.write(self.address as u8, value, now),
            0x27 => {
                if value >> 6 != self.special_mode {
                    self.run(now, listening);
                    self.special_mode = value >> 6;
                    self.update_channel_3();
                    self.timers.catch_up(now);
                    self.timers.unheard = false;
                }
                self.timers.write_control(value, now);
            }
            0x2A => {
                self.dac = value;
                if listening {
                    self.dac_changes.push((now, value));
                }
            }
            _ => {
                self.run(now, listening);
                self.write_tone(value);
            }
        }
    }

    fn write_tone(&mut self, value: u8) {
        let half = usize::from(self.address >> 8) * 3;
        let register = self.address as u8;
        match register {
            0x22 if half == 0 => {
                if value & 8 == 0 {
                    self.lfo_step = 0;
                } else if self.lfo & 8 == 0 {
                    self.lfo_left = LFO_PERIODS[usize::from(value & 7)];
                }
                self.lfo = value & 0xF;
                for channel in &mut self.channels {
                    channel.lfo_moved();
                }
            }
            0x28 if half == 0 => {
                let number = usize::from(value & 3) + usize::from(value >> 2 & 1) * 3;
                if value & 3 != 3 {
                    let channel = &mut self.channels[number];
                    channel.update(self.lfo_step);
                    channel.press(value >> 4);
                }
            }
            0x2B if half == 0 => self.dac_on = value & 0x80 != 0,
            0x30..=0x9F if register & 3 != 3 => {
                let channel = &mut self.channels[half + usize::from(register & 3)];
                let operator = &mut channel.operators[OPERATORS[usize::from(register >> 2 & 3)]];
                let envelope = &mut operator.envelope;
                match register >> 4 {
                    3 => {
                        operator.multiple = value & 0xF;
                        operator.detune = value >> 4 & 7;
                    }
                    4 => operator.total_level = value & 0x7F,
                    5 => {
                        operator.key_scale = value >> 6;
                        envelope.rates[0] = value & 0x1F;
                    }
                    6 => {
                        operator.tremolo = value & 0x80 != 0;
                        envelope.rates[1] = value & 0x1F;
                    }
                    7 => envelope.rates[2] = value & 0x1F,
                    8 => {
                        envelope.rates[3] = (value & 0xF) << 1 | 1;
                        let level = u16::from(value >> 4);
                        // The last step goes almost to silence.
                        envelope.sustain_level = if level == 15 { 31 } else { level } << 5;
                    }
                    _ => envelope.repeat = value & 0xF,
                }
                channel.stale = true;
            }
            0xA0..=0xA2 => {
                let number = half + usize::from(register & 3);
                let frequency = u16::from(self.frequency_latch) << 8 | u16::from(value);
                self.channels[number].frequencies[3] = frequency;
                if number == 2 {
                    self.update_channel_3();
                } else {
                    self.channels[number].frequencies = [frequency; 4];
                }
                self.channels[number].stale = true;
            }
            0xA4..=0xA6 => self.frequency_latch = value & 0x3F,
            0xA8..=0xAA if half == 0 => {
                let frequency = u16::from(self.special_latch) << 8 | u16::from(value);
                self.special[usize::from(register & 3)] = frequency;
                self.update_channel_3();
            }
            0xAC..=0xAE if half == 0 => self.special_latch = value & 0x3F,
            0xB0..=0xB2 => {
                let channel = &mut self.channels[half + usize::from(register & 3)];
                channel.algorithm = value & 7;
                channel.feedback = value >> 3 & 7;
            }
            0xB4..=0xB6 => {
                let channel = &mut self.channels[half + usize::from(register & 3)];
                channel.sides = value >> 6;
                channel.tremolo = value >> 4 & 3;
                channel.vibrato = value & 7;
                channel.stale = true;
            }
            _ => {}
        }
    }

    /// In its special mode each operator of channel 3 has its own frequency.
    fn update_channel_3(&mut self) {
        let channel = &mut self.channels[2];
        let common = channel.frequencies[3];
        channel.frequencies = if self.special_mode != 0 {
            [self.special[1], self.special[2], self.special[0], common]
        } else {
            [common; 4]
        };
        channel.stale = true;
    }
}

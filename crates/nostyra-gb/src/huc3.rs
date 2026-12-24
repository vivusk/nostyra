//! Hudson's HuC3: banks, an infrared port and a clock that is talked to in half bytes.
//!
//! Like in mGBA, the clock is not part of the save file: it only lives on in save states.

use nostyra_core_kit::state_fields;

const CLOCKS_PER_SECOND: u64 = 4_194_304;
const MINUTES_PER_DAY: u64 = 1440;

pub struct HuC3 {
    /// 256 half bytes; the time is exchanged through the first six.
    memory: [u8; 256],
    address: u8,
    command: u8,
    response: u8,
    /// Seconds the clock shows, counted from day 0, and the Unix time they belong to.
    seconds: u64,
    time: u64,
    /// Without a host clock: clocks since the last second.
    fraction: u64,
}

state_fields!(HuC3: memory, address, command, response, seconds, time, fraction);

impl Default for HuC3 {
    fn default() -> Self {
        Self {
            memory: [0; 256],
            address: 0,
            command: 0,
            response: 0,
            seconds: 0,
            time: 0,
            fraction: 0,
        }
    }
}

impl HuC3 {
    pub fn update(&mut self, now: Option<u64>, clocks: u64) {
        match now {
            Some(now) => {
                if self.time != 0 {
                    let passed = now.saturating_sub(self.time);
                    self.seconds = self.seconds.wrapping_add(passed);
                }
                self.time = now;
            }
            None => {
                self.fraction = self.fraction % CLOCKS_PER_SECOND + clocks;
                let passed = self.fraction / CLOCKS_PER_SECOND;
                self.seconds = self.seconds.wrapping_add(passed);
                self.fraction %= CLOCKS_PER_SECOND;
            }
        }
    }

    /// `mode` is the value in the enable register, which says what the window shows.
    pub fn read(&self, mode: u8) -> u8 {
        match mode {
            0xC => 0x80 | (self.command & 7) << 4 | self.response,
            // Always ready.
            0xD => 0xFF,
            // No light on the infrared port.
            0xE => 0xC0,
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, mode: u8, value: u8) {
        match mode {
            0xB => self.command = (value >> 4 & 7) | value << 4,
            0xD if value & 1 == 0 => self.execute(),
            _ => {}
        }
    }

    fn execute(&mut self) {
        let argument = self.command >> 4;
        match self.command & 7 {
            1 => {
                self.response = self.memory[usize::from(self.address)] & 0xF;
                self.address = self.address.wrapping_add(1);
            }
            3 => {
                self.memory[usize::from(self.address)] = argument;
                self.address = self.address.wrapping_add(1);
            }
            4 => self.address = self.address & 0xF0 | argument,
            5 => self.address = self.address & 0x0F | argument << 4,
            6 => match argument {
                0 => {
                    let minutes = self.seconds / 60;
                    let (minute, day) = (minutes % MINUTES_PER_DAY, minutes / MINUTES_PER_DAY);
                    let digits = minute | (day & 0xFFF) << 12;
                    for i in 0..6 {
                        self.memory[i] = (digits >> (4 * i) & 0xF) as u8;
                    }
                }
                1 => {
                    let digits =
                        (0..6).fold(0, |sum, i| sum | u64::from(self.memory[i] & 0xF) << (4 * i));
                    let (minute, day) = (digits & 0xFFF, digits >> 12);
                    self.seconds = (day * MINUTES_PER_DAY + minute) * 60;
                }
                // The game asks whether the chip is there.
                2 => self.response = 1,
                _ => {}
            },
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(chip: &mut HuC3, command: u8) -> u8 {
        chip.write(0xB, command);
        chip.write(0xD, 0xFE);
        chip.read(0xC) & 0xF
    }

    #[test]
    fn sets_and_reads_the_time() {
        let mut chip = HuC3::default();
        chip.update(Some(1_000), 0);
        run(&mut chip, 0x40);
        run(&mut chip, 0x50);
        // 13:07 is minute 787 = 0x313, day 0x125.
        for digit in [3, 1, 3, 5, 2, 1] {
            run(&mut chip, 0x30 | digit);
        }
        run(&mut chip, 0x61);
        // 11 hours later it is the next day.
        chip.update(Some(1_000 + 11 * 3600), 0);
        run(&mut chip, 0x60);
        run(&mut chip, 0x40);
        let digits: Vec<u8> = (0..6).map(|_| run(&mut chip, 0x10)).collect();
        assert_eq!(digits, [7, 0, 0, 6, 2, 1]);
        assert_eq!(run(&mut chip, 0x62), 1);
    }
}

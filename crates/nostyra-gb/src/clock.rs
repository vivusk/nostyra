//! The MBC3's clock.
//!
//! It follows the computer's clock, so it also ran while the game was off. The frontend sees
//! it as the 48 bytes that mGBA and VBA-M use: five counters as 32-bit numbers, the five
//! latched ones, and the Unix time (UTC) they belong to.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

pub const BLOCK: usize = 48;
/// Clocks in a second, for platforms without a clock of their own.
const SECOND: u64 = 4_194_304;
/// Start of 1990. A platform without a clock counts from zero: such a time says nothing about
/// when the game was saved.
const EARLIEST_TIME: u64 = 631_152_000;
const HALTED: u8 = 0x40;
const DAY_CARRY: u8 = 0x80;
/// Bits each counter has: seconds, minutes, hours, days, and day bit 8 with the flags.
const BITS: [u8; 5] = [0x3F, 0x3F, 0x1F, 0xFF, 0xC1];

/// Unix time, or `None` where there is no clock to ask: plain WebAssembly.
///
/// The kit's `local_time` does not do: files shared with mGBA hold UTC.
pub fn unix_time() -> Option<u64> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    return std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|time| time.as_secs());
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    None
}

pub struct CartridgeClock {
    counters: [u8; 5],
    latched: [u8; 5],
    /// Unix time the counters belong to, unknown if before `EARLIEST_TIME`.
    time: u64,
    /// Clocks since the last second, without a clock to ask.
    fraction: u64,
    /// What the frontend sees, and what was last written there.
    block: [u8; BLOCK],
    written: [u8; BLOCK],
}

state_fields!(CartridgeClock: counters, latched, time, fraction);

impl CartridgeClock {
    pub fn new() -> Self {
        let mut clock = Self {
            counters: [0; 5],
            latched: [0; 5],
            time: unix_time().unwrap_or(0),
            fraction: 0,
            block: [0; BLOCK],
            written: [0; BLOCK],
        };
        clock.publish();
        clock
    }

    pub fn block(&mut self) -> &mut [u8] {
        &mut self.block
    }

    /// Called before every frame, which takes `clocks`; `now` is the Unix time if known.
    pub fn update(&mut self, now: Option<u64>, clocks: u64) {
        if self.block != self.written {
            self.import();
        }
        let is_real = |time: u64| time >= EARLIEST_TIME;
        let now = now.filter(|&time| is_real(time)).unwrap_or_else(|| {
            self.fraction += clocks;
            let seconds = self.fraction / SECOND;
            self.fraction %= SECOND;
            self.time.saturating_add(seconds)
        });
        if now != self.time {
            // A computer clock that was put back must not stop the game's, and from an
            // unknown time the counters just go on.
            if is_real(self.time) || !is_real(now) {
                self.advance(now.saturating_sub(self.time));
            }
            self.time = now;
            self.publish();
        }
    }

    /// The frontend has loaded a file.
    fn import(&mut self) {
        self.written = self.block;
        let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| self.block[4 * at + i]));
        let time = u64::from(word(10)) | u64::from(word(11)) << 32;
        // Fresh memory: no clock was ever saved.
        if time == u64::MAX {
            return;
        }
        self.counters = std::array::from_fn(|i| word(i) as u8 & BITS[i]);
        self.latched = std::array::from_fn(|i| word(5 + i) as u8 & BITS[i]);
        // Only 32 bits of time in files of older programs, with whatever came after.
        self.time = if word(11) > 0xFF {
            time & 0xFFFF_FFFF
        } else {
            time
        };
    }

    /// mGBA goes on from the latched counters, so both groups hold the current ones.
    pub fn publish(&mut self) {
        let time = self.time.to_le_bytes();
        self.block = [0; BLOCK];
        for (i, &counter) in self.counters.iter().enumerate() {
            self.block[4 * i] = counter;
            self.block[20 + 4 * i] = counter;
        }
        self.block[40..].copy_from_slice(&time);
        self.written = self.block;
    }

    pub fn latch(&mut self) {
        self.latched = self.counters;
    }

    pub fn read(&self, register: usize) -> u8 {
        self.latched.get(register).copied().unwrap_or(0xFF)
    }

    pub fn write(&mut self, register: usize, value: u8) {
        if let Some(counter) = self.counters.get_mut(register) {
            *counter = value & BITS[register];
            self.latched[register] = *counter;
            self.publish();
        }
    }

    fn advance(&mut self, mut seconds: u64) {
        if self.counters[4] & HALTED != 0 {
            return;
        }
        // A game can set 61 seconds or 30 hours; those count on until their bits overflow.
        while seconds > 0 && !self.is_in_range() {
            self.tick();
            seconds -= 1;
        }
        if seconds == 0 {
            return;
        }
        let [s, m, h, day, high] = self.counters.map(u64::from);
        let total = s + 60 * m + 3600 * h + seconds;
        let days = (day | (high & 1) << 8) + total / 86_400;
        let carry = if days > 0x1FF { DAY_CARRY } else { 0 };
        self.counters = [
            (total % 60) as u8,
            (total / 60 % 60) as u8,
            (total / 3600 % 24) as u8,
            days as u8,
            high as u8 & !1 | (days >> 8 & 1) as u8 | carry,
        ];
    }

    fn is_in_range(&self) -> bool {
        self.counters[0] < 60 && self.counters[1] < 60 && self.counters[2] < 24
    }

    /// One second, counting as the chip does: a counter past its usual end only wraps.
    fn tick(&mut self) {
        for (i, end) in [(0, 60), (1, 60), (2, 24)] {
            self.counters[i] = (self.counters[i] + 1) & BITS[i];
            if self.counters[i] != end {
                return;
            }
            self.counters[i] = 0;
        }
        self.counters[3] = self.counters[3].wrapping_add(1);
        if self.counters[3] == 0 {
            if self.counters[4] & 1 != 0 {
                self.counters[4] |= DAY_CARRY;
            }
            self.counters[4] ^= 1;
        }
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>) {
        StateItem::sync(self, codec);
        if codec.is_loading() {
            for (counter, bits) in self.counters.iter_mut().zip(BITS) {
                *counter &= bits;
            }
            self.fraction %= SECOND;
            self.publish();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Some day in 2025.
    const NOW: u64 = 1_766_000_000;

    fn clock(counters: [u8; 5], time: u64) -> CartridgeClock {
        let mut clock = CartridgeClock::new();
        (clock.counters, clock.time) = (counters, time);
        clock.publish();
        clock
    }

    fn after(counters: [u8; 5], seconds: u64) -> [u8; 5] {
        let mut clock = clock(counters, NOW);
        clock.update(Some(NOW + seconds), 0);
        clock.counters
    }

    #[test]
    fn counts_like_the_chip() {
        assert_eq!(after([59, 59, 23, 255, 0], 1), [0, 0, 0, 0, 1]);
        assert_eq!(after([59, 59, 23, 255, 1], 1), [0, 0, 0, 0, 0x80]);
        assert_eq!(
            after([1, 2, 3, 4, 0x80], 86_400 * 2 + 5),
            [6, 2, 3, 6, 0x80]
        );
        assert_eq!(after([1, 2, 3, 4, HALTED], 99), [1, 2, 3, 4, HALTED]);
        // Out of range: 63 seconds go to 0 without a carry.
        assert_eq!(after([63, 5, 0, 0, 0], 1), [0, 5, 0, 0, 0]);
        assert_eq!(after([59, 63, 31, 7, 0], 1), [0, 0, 31, 7, 0]);
        assert_eq!(after([0, 0, 24, 0, 0], 8 * 3600), [0, 0, 0, 0, 0]);
    }

    /// The formula and the second-by-second way agree.
    #[test]
    fn long_and_short_steps_agree() {
        let mut slow = clock([50, 58, 23, 254, 0], 0);
        for _ in 0..200_000 {
            slow.tick();
        }
        assert_eq!(after([50, 58, 23, 254, 0], 200_000), slow.counters);
    }

    /// A file as mGBA writes it, an hour old.
    #[test]
    fn a_loaded_file_catches_up() {
        let mut clock = clock([0; 5], NOW);
        let mut file = [0; BLOCK];
        for (i, value) in [3, 2, 4, 4, 0, 3, 2, 4, 4, 0].into_iter().enumerate() {
            file[4 * i] = value;
        }
        file[40..].copy_from_slice(&(NOW - 3600).to_le_bytes());
        clock.block().copy_from_slice(&file);
        clock.update(Some(NOW), 0);
        assert_eq!(clock.counters, [3, 2, 5, 4, 0]);
        // Fresh memory changes nothing.
        clock.block().fill(0xFF);
        clock.update(Some(NOW + 1), 0);
        assert_eq!(clock.counters, [4, 2, 5, 4, 0]);
        assert_eq!(clock.block()[40..], (NOW + 1).to_le_bytes());
    }

    #[test]
    fn runs_on_emulated_time_without_a_host_clock() {
        let mut clock = clock([0; 5], 0);
        for _ in 0..600 {
            clock.update(None, 70_224);
        }
        assert_eq!(clock.counters[0], 10);
    }

    /// Played for 100 seconds in a browser that had no time to offer, then on a computer.
    #[test]
    fn an_unknown_time_does_not_make_the_clock_jump() {
        let mut browser = clock([30, 59, 23, 7, 0], 0);
        for _ in 0..6_000 {
            browser.update(None, 70_224);
        }
        let played = browser.counters;
        assert_eq!(played, [10, 1, 0, 8, 0]);
        // As a file, and as a save state, which holds the same fields.
        let mut computer = clock([0; 5], NOW);
        computer.block().copy_from_slice(&browser.block);
        let restored = clock(played, browser.time);
        for mut clock in [computer, restored] {
            clock.update(Some(NOW), 0);
            assert_eq!(clock.counters, played);
            clock.update(Some(NOW + 5), 0);
            assert_eq!(clock.counters, [15, 1, 0, 8, 0]);
            assert_eq!(clock.block()[40..], (NOW + 5).to_le_bytes());
        }
        // Back in the browser it goes on, and even a file from the first second counts.
        let mut again = clock([0; 5], 0);
        let mut file = browser.block;
        file[40..].fill(0);
        again.block().copy_from_slice(&file);
        again.update(None, 60 * 70_224);
        assert_eq!(again.counters, [11, 1, 0, 8, 0]);
    }

    /// A real time stays real without a clock to ask, so the computer catches up later.
    #[test]
    fn a_real_time_survives_a_platform_without_a_clock() {
        let mut clock = clock([0; 5], NOW);
        for _ in 0..600 {
            clock.update(None, 70_224);
        }
        assert_eq!(clock.time, NOW + 10);
        clock.update(Some(NOW + 60), 0);
        assert_eq!(clock.counters, [0, 1, 0, 0, 0]);
    }

    /// A computer whose clock was lost starts in 1970 or so.
    #[test]
    fn a_computer_without_the_right_time_counts_like_a_browser() {
        let mut clock = clock([0; 5], NOW);
        for second in 0..600 {
            clock.update(Some(second), 70_224);
        }
        assert_eq!((clock.counters[0], clock.time), (10, NOW + 10));
    }
}

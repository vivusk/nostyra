//! The radio with nobody near: games can check it, switch it on, listen and send, but no
//! one ever answers.

use nostyra_core_kit::state_fields;

use crate::console::{Console, ARM7};
use crate::interrupts::line;
use crate::radio_registers::*;

const NEVER: u64 = u64::MAX;

/// Cycles of the time line in a second.
const CYCLES: u128 = 67_027_964;
const MICROSECONDS: u128 = 1_000_000;

/// Bits of W_IF.
const SENT: u16 = 1 << 1;
const SENDING: u16 = 1 << 7;
const WRITTEN: u16 = 1 << 8;
const READ: u16 = 1 << 9;
const AWAKE: u16 = 1 << 11;
const AFTER_BEACON: u16 = 1 << 13;
const BEACON: u16 = 1 << 14;
const BEFORE_BEACON: u16 = 1 << 15;

/// The result of a beacon in W_TXSTAT.
const BEACON_SENT: u16 = 0x0301;

/// Without a power supply; bit 9 of W_POWERSTATE.
const ASLEEP: u16 = 1 << 9;

pub struct Radio {
    registers: [u16; COUNT],
    memory: [u16; 0x1000],
    baseband: [u8; 0x69],
    chip: [u32; 32],
    /// W_US_COUNT as it was at the time `since`.
    counter: u64,
    since: u64,
    /// When the counter reaches the next 1024 microseconds.
    pub due: u64,
}

state_fields!(Radio: registers, memory, baseband, chip, counter, since, due);

impl Default for Radio {
    fn default() -> Self {
        Self {
            registers: FIRST,
            memory: [0; 0x1000],
            baseband: [0; 0x69],
            chip: [0; 32],
            counter: 0,
            since: 0,
            due: NEVER,
        }
    }
}

impl Radio {
    fn at(&self, offset: u16) -> u16 {
        self.registers[usize::from(offset / 2) % COUNT]
    }

    fn at_mut(&mut self, offset: u16) -> &mut u16 {
        &mut self.registers[usize::from(offset / 2) % COUNT]
    }

    /// Whether W_IF has something that W_IE wants.
    fn wants(&self) -> bool {
        self.at(REQUESTS) & self.at(ENABLED) != 0
    }

    fn raise(&mut self, interrupts: u16) {
        *self.at_mut(REQUESTS) |= interrupts;
    }

    fn counts(&self) -> bool {
        self.at(COUNTER_ON) & 1 != 0 && self.at(POWER_COUNTER) & 1 == 0
    }

    fn count(&self, now: u64) -> u64 {
        if !self.counts() {
            return self.counter;
        }
        let cycles = u128::from(now.saturating_sub(self.since));
        self.counter
            .wrapping_add((cycles * MICROSECONDS / CYCLES) as u64)
    }

    fn plan(&mut self) {
        self.due = if self.counts() {
            let left = u128::from(1024 - (self.counter & 1023));
            self.since + (left * CYCLES).div_ceil(MICROSECONDS) as u64
        } else {
            NEVER
        };
    }

    /// The counter goes on from `counter`.
    fn set_count(&mut self, counter: u64, now: u64) {
        (self.counter, self.since) = (counter, now);
        self.plan();
    }

    /// 1024 microseconds are over.
    fn tick(&mut self) {
        self.counter = (self.counter | 1023).wrapping_add(1);
        self.since = self.due;
        self.plan();
        let after = self.at(POST_BEACON);
        if after != 0 {
            *self.at_mut(POST_BEACON) = after - 1;
            if after == 1 {
                self.raise(AFTER_BEACON);
            }
        }
        let left = self.at(BEACON_COUNT).wrapping_sub(1);
        *self.at_mut(BEACON_COUNT) = left;
        let compares = self.at(COMPARE_ON) & 1 != 0;
        let before = self.at(PRE_BEACON).div_ceil(1024);
        if compares && left == before {
            self.raise(BEFORE_BEACON);
        }
        let compare = (0..4).fold(0, |all, i| {
            all | u64::from(self.at(COMPARE + 2 * i)) << (16 * i)
        });
        if left == 0 || compares && compare == self.counter {
            self.beacon(compares);
        }
    }

    /// Time for a beacon, of this console or of another one.
    fn beacon(&mut self, is_heard: bool) {
        *self.at_mut(BEACON_COUNT) = self.at(BEACON_INTERVAL);
        *self.at_mut(POST_BEACON) = 0xFFFF;
        *self.at_mut(SEND_REQUESTS) &= !0xD;
        let listen = match self.at(LISTEN_COUNT) {
            0 => self.at(LISTEN_INTERVAL),
            count => count,
        };
        *self.at_mut(LISTEN_COUNT) = listen.saturating_sub(1);
        if is_heard {
            self.raise(BEACON);
        }
        if self.at(BEACON_PLACE) >> 15 != 0 {
            self.raise(SENDING);
            // Programs that want to hear of it wait for this result.
            if self.at(TELLS_SENT) >> 15 != 0 {
                *self.at_mut(SEND_STATUS) = BEACON_SENT;
                self.raise(SENT);
            }
        }
    }

    /// Sends what is requested, the last place first. It takes no time.
    fn send(&mut self) {
        for (place, request) in [(2, 3), (1, 2), (0, 0)] {
            let offset = SEND_PLACE + 4 * place;
            let value = self.at(offset);
            if value >> 15 == 0 || self.at(SEND_REQUESTS) >> request & 1 == 0 {
                continue;
            }
            *self.at_mut(offset) = value & 0x7FFF;
            // A header of 12 bytes, then the frame, where the receiver comes after 4 bytes.
            // Only what goes to everybody needs no answer.
            let header = usize::from(value & 0xFFF);
            let is_for_all = self.memory[(header + 8) & 0xFFF] & 1 != 0;
            let result = if is_for_all { 1 } else { 3 };
            self.memory[header] = result;
            *self.at_mut(SEND_STATUS) = result | place << 12;
            self.raise(SENDING | SENT);
        }
    }

    /// The next place in the ring of W_RXBUF or W_TXBUF.
    fn step(&mut self, at: u16, gap: u16, skip: u16, count: u16, interrupt: u16) {
        let mut next = self.at(at).wrapping_add(2) & 0x1FFE;
        let (begin, end) = (self.at(READ_BEGIN) & 0x1FFE, self.at(READ_END) & 0x1FFE);
        if at == READ_AT && next == end {
            next = begin;
        }
        if next == self.at(gap) {
            next = next.wrapping_add(self.at(skip) << 1);
            if at == READ_AT && next >= end {
                next = next.wrapping_add(begin).wrapping_sub(end);
            }
        }
        *self.at_mut(at) = next & 0x1FFE;
        let left = self.at(count);
        if left != 0 {
            *self.at_mut(count) = left - 1;
            if left == 1 {
                self.raise(interrupt);
            }
        }
    }

    /// `address` is even.
    fn read(&mut self, address: u32, now: u64) -> u16 {
        let offset = address as u16 & 0xFFE;
        match address & 0x7FFF {
            0x2000..=0x3FFF => 0xFFFF,
            0x4000..=0x5FFF => self.memory[(address >> 1 & 0xFFF) as usize],
            _ if usize::from(offset / 2) >= COUNT => 0xFFFF,
            _ => match offset {
                RANDOM => ((now >> 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 53) as u16,
                COUNTER..=COUNTER_END => (self.count(now) >> (8 * (offset - COUNTER))) as u16,
                READ_DATA => {
                    let value = self.memory[usize::from(self.at(READ_AT) / 2) & 0xFFF];
                    *self.at_mut(READ_DATA) = value;
                    self.step(READ_AT, READ_GAP, READ_SKIP, READ_COUNT, READ);
                    value
                }
                _ => self.at(offset),
            },
        }
    }

    fn write(&mut self, address: u32, value: u16, now: u64) {
        let offset = address as u16 & 0xFFE;
        match address & 0x7FFF {
            0x2000..=0x3FFF => return,
            0x4000..=0x5FFF => {
                self.memory[(address >> 1 & 0xFFF) as usize] = value;
                return;
            }
            _ if usize::from(offset / 2) >= COUNT => return,
            _ => {}
        }
        let count = self.count(now);
        let mask = MASKS[usize::from(offset / 2)];
        let old = self.at(offset);
        *self.at_mut(offset) = old & !mask | value & mask;
        match offset {
            MODE => self.set_mode(old, value),
            REQUESTS => *self.at_mut(REQUESTS) &= !value,
            REQUESTS_SET => self.raise(value & !(1 << 10)),
            RECEIVE if value & 1 != 0 => *self.at_mut(RECEIVED_TO) = self.at(RECEIVE_AT),
            POWER_STATE => {
                let can_wake = self.at(POWER_COUNTER) & 1 == 0 && self.at(MODE) & 1 != 0;
                if value & 2 != 0 && can_wake {
                    *self.at_mut(POWER_STATE) = 0;
                    (*self.at_mut(PINS), *self.at_mut(STATUS)) = (0x84, 1);
                    self.raise(AWAKE);
                }
            }
            POWER_FORCE if value >> 15 != 0 => {
                if value & 1 != 0 {
                    *self.at_mut(POWER_STATE) |= ASLEEP;
                    *self.at_mut(SEND_REQUESTS) = 0;
                    self.rest();
                } else {
                    *self.at_mut(POWER_STATE) &= !ASLEEP;
                }
            }
            WRITE_DATA => {
                self.memory[usize::from(self.at(WRITE_AT) / 2) & 0xFFF] = value;
                self.step(WRITE_AT, WRITE_GAP, WRITE_SKIP, WRITE_COUNT, WRITTEN);
            }
            SEND_CLEAR => *self.at_mut(SEND_REQUESTS) &= !(value & 15),
            SEND_SET => {
                *self.at_mut(SEND_REQUESTS) |= value & 15;
                self.send();
            }
            0x0A0 | 0x0A4 | 0x0A8 => self.send(),
            SEND_RESET => {
                for (bit, place) in [(0, 0x0A0), (1, 0x090), (2, 0x0A4), (3, 0x0A8), (7, 0x094)] {
                    if value >> bit & 1 != 0 {
                        *self.at_mut(place) &= 0x7FFF;
                    }
                }
            }
            COUNTER_ON | POWER_COUNTER => self.set_count(count, now),
            COUNTER..=COUNTER_END => {
                let shift = 8 * (offset - COUNTER);
                let others = count & !(0xFFFF << shift);
                self.set_count(others | u64::from(value) << shift, now);
            }
            COMPARE_ON if value & 2 != 0 => self.beacon(true),
            BASEBAND_WRITE => *self.at_mut(BASEBAND_WRITE) = value & 0xFF,
            BASEBAND_CONTROL => self.ask_baseband(value),
            CHIP_CONTROL => self.ask_chip(value),
            _ => {}
        }
    }

    fn rest(&mut self) {
        (*self.at_mut(PINS), *self.at_mut(STATUS)) = (0x46, 9);
    }

    fn set_mode(&mut self, old: u16, value: u16) {
        if value & !old & 1 != 0 {
            self.rest();
        }
        if value >> 13 & 1 != 0 {
            for offset in [RECEIVE_AT, 0x0C0, 0x0C4, 0x1A4] {
                *self.at_mut(offset) = 0;
            }
        }
        if value >> 14 & 1 != 0 {
            for offset in RESET {
                *self.at_mut(offset) = FIRST[usize::from(offset / 2)];
            }
        }
    }

    /// W_BB_CNT.
    fn ask_baseband(&mut self, value: u16) {
        let index = usize::from(value & 0xFF);
        match value >> 12 {
            5 => {
                let new = self.at(BASEBAND_WRITE) as u8;
                if let Some(register) = self.baseband.get_mut(index) {
                    *register = new;
                }
                *self.at_mut(BASEBAND_WRITE) = 0;
            }
            6 => {
                *self.at_mut(BASEBAND_READ) = match index {
                    0x00 => 0x6D,
                    0x0D..=0x12 | 0x16..=0x1A | 0x27 | 0x4D | 0x5E..=0x61 | 0x66 => 0,
                    0x5D => 1,
                    0x64 => 0xFF,
                    _ => self.baseband.get(index).map_or(0, |&value| value.into()),
                }
            }
            _ => {}
        }
    }

    /// W_RF_DATA2, with 24 bits a time.
    fn ask_chip(&mut self, value: u16) {
        let register = &mut self.chip[usize::from(value >> 2 & 31)];
        if value >> 7 & 1 == 0 {
            *register = u32::from(value & 3) << 16 | u32::from(self.registers[0xBF]);
        } else {
            let [low, high] = [*register as u16, (*register >> 16) as u16];
            *self.at_mut(CHIP_DATA) = low;
            *self.at_mut(CHIP_CONTROL) = value & !3 | high;
        }
    }

    /// Brings values of a damaged state back into reach.
    pub fn repair(&mut self, earliest: u64, latest: u64) {
        self.since = self.since.min(latest);
        if self.counts() {
            // What was missed is made up for one tick at a time.
            self.since = self.since.max(earliest);
        }
        self.plan();
    }
}

impl Console {
    /// `size` is 1, 2 or 4 bytes. The value lies where it belongs in the word.
    pub(crate) fn read_radio(&mut self, address: u32, size: usize, now: u64) -> u32 {
        if address & 0xFF_0000 != 0x80_0000 {
            return 0;
        }
        let wanted = self.radio.wants();
        let mut value = 0;
        for half in [address & !3, address & !3 | 2] {
            if size == 4 || half == address & !1 {
                value |= u32::from(self.radio.read(half, now)) << (8 * (half & 2));
            }
        }
        self.after_radio(wanted);
        value
    }

    /// Single bytes cannot be written.
    pub(crate) fn write_radio(&mut self, address: u32, value: &[u8], now: u64) {
        if address & 0xFF_0000 != 0x80_0000 {
            return;
        }
        let wanted = self.radio.wants();
        let first = address & !(value.len() as u32 - 1) & !1;
        for (half, at) in value.as_chunks().0.iter().zip((first..).step_by(2)) {
            self.radio.write(at, u16::from_le_bytes(*half), now);
        }
        self.after_radio(wanted);
        self.expect(ARM7, self.radio.due);
    }

    pub(crate) fn radio_event(&mut self) {
        let wanted = self.radio.wants();
        self.radio.tick();
        self.after_radio(wanted);
    }

    /// The processor hears only of the first request.
    fn after_radio(&mut self, wanted: bool) {
        if !wanted && self.radio.wants() {
            self.request(ARM7, line::RADIO);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_keep_what_can_be_written() {
        let mut radio = Radio::default();
        for (address, wanted) in [(0x8018, 0x5A5A), (0x8058, 0x1A5A), (0x8130, 0x0A5A)] {
            radio.write(address, 0x5A5A, 0);
            assert_eq!(radio.read(address, 0), wanted);
        }
        assert_eq!(radio.read(0x8000, 0), 0x1440);
        radio.write(0x815A, 0x55, 0);
        radio.write(0x8158, 0x5001, 0);
        radio.write(0x8158, 0x6001, 0);
        assert_eq!(radio.read(0x815C, 0), 0x55);
    }

    #[test]
    fn a_beacon_comes_after_its_interval() {
        let mut radio = Radio::default();
        for (address, value) in [
            (0x8036, 0),
            (0x808C, 3),
            (0x811C, 3),
            (0x80EA, 1),
            (0x80E8, 1),
        ] {
            radio.write(address, value, 0);
        }
        for number in 1..=3 {
            assert_eq!(radio.read(0x8010, 0) & BEACON, 0, "after {number}");
            radio.tick();
        }
        assert_eq!(radio.read(0x8010, 0) & BEACON, BEACON);
        assert_eq!(radio.read(0x80F8, radio.since), 3 * 1024);
        // Three times 1024 microseconds, each rounded up to whole cycles.
        assert!((205_910..205_913).contains(&radio.since));
    }

    #[test]
    fn a_beacon_of_its_own_has_a_result() {
        let mut radio = Radio::default();
        radio.write(0x8080, 0x8000, 0);
        radio.beacon(true);
        assert_eq!(radio.read(0x8010, 0), BEACON | SENDING);
        radio.write(0x8008, 0x8000, 0);
        radio.beacon(true);
        assert_eq!(radio.read(0x8010, 0), BEACON | SENDING | SENT);
        assert_eq!(radio.read(0x80B8, 0), BEACON_SENT);
    }

    #[test]
    fn frames_are_sent_and_nobody_answers() {
        let mut radio = Radio::default();
        for (receiver, result) in [(0xFFFF, 1), (0x0900, 3)] {
            radio.write(0x4010, receiver, 0);
            radio.write(0x80A0, 0x8000, 0);
            radio.write(0x80AE, 1, 0);
            assert_eq!(radio.read(0x80A0, 0), 0);
            assert_eq!(radio.read(0x4000, 0), result);
        }
        assert_ne!(radio.read(0x8010, 0) & SENT, 0);
    }
}

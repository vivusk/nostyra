//! Namco 163: up to eight waves of any shape, which it plays in turn.

use nostyra_core_kit::state_fields;

use super::{repair_timer, Chip};

/// CPU cycles that the chip spends on a voice before it goes on to the next.
const TURN: i32 = 15;
/// For one step of a wave's product with its volume, if it is the only voice, by submapper:
/// each game's board has its own resistor. Where the file does not say which, a sound
/// between theirs has to do.
const VOLUMES: [i32; 6] = [91, 91, 0, 63, 106, 137];

pub struct Namco163Sound {
    /// Waves, and from 0x40 on eight bytes for each voice.
    ram: [u8; 128],
    address: u8,
    advance: bool,
    off: bool,
    voice: u8,
    outputs: [i16; 8],
    next: i32,
    volume: i32,
}

state_fields!(Namco163Sound: ram, address, advance, off, voice, outputs, next);

impl Namco163Sound {
    pub fn new(submapper: u8) -> Self {
        Self {
            volume: VOLUMES[usize::from(submapper).min(VOLUMES.len() - 1)],
            ram: [0; 128],
            address: 0,
            advance: false,
            off: false,
            voice: 0,
            outputs: [0; 8],
            next: 0,
        }
    }

    /// How many voices play; they are the last ones.
    fn count(&self) -> u8 {
        (self.ram[0x7F] >> 4 & 7) + 1
    }

    fn step_address(&mut self) {
        if self.advance {
            self.address = (self.address + 1) & 0x7F;
        }
    }
}

impl Chip for Namco163Sound {
    fn write(&mut self, address: u16, value: u8, _clock: i32) {
        match address & 0xF800 {
            0x4800 => {
                self.ram[usize::from(self.address & 0x7F)] = value;
                self.step_address();
            }
            0xE000 => self.off = value & 0x40 != 0,
            0xF800 => {
                self.address = value & 0x7F;
                self.advance = value & 0x80 != 0;
            }
            _ => {}
        }
    }

    fn read(&mut self, address: u16) -> Option<u8> {
        if address & 0xF800 != 0x4800 {
            return None;
        }
        let value = self.ram[usize::from(self.address & 0x7F)];
        self.step_address();
        Some(value)
    }

    fn next(&self) -> i32 {
        self.next
    }

    fn step(&mut self) {
        self.next += TURN;
        if self.off {
            return;
        }
        let voice = usize::from(self.voice & 7);
        let registers = &mut self.ram[0x40 + voice * 8..][..8];
        let wide = |index: usize| u32::from(registers[index]);
        let speed = wide(0) | wide(2) << 8 | (wide(4) & 3) << 16;
        let length = (256 - (wide(4) & 0xFC)) << 16;
        let phase = (wide(1) | wide(3) << 8 | wide(5) << 16) + speed;
        let phase = phase % length;
        registers[1] = phase as u8;
        registers[3] = (phase >> 8) as u8;
        registers[5] = (phase >> 16) as u8;
        let volume = i16::from(registers[7] & 0xF);
        let place = (phase >> 16) as u8;
        let place = place.wrapping_add(registers[6]);
        let sample = self.ram[usize::from(place >> 1)] >> ((place & 1) * 4) & 0xF;
        self.outputs[voice] = (i16::from(sample) - 8) * volume;
        let first = 8 - self.count();
        self.voice = if self.voice <= first {
            7
        } else {
            self.voice - 1
        };
    }

    fn level(&self) -> i32 {
        if self.off {
            return 0;
        }
        // Switching between the voices is too fast to hear: what remains is the average.
        let count = usize::from(self.count());
        let sum: i32 = self.outputs[8 - count..]
            .iter()
            .copied()
            .map(i32::from)
            .sum();
        sum * self.volume / count as i32
    }

    fn finish_frame(&mut self, cycles: i32) {
        self.next -= cycles;
    }

    fn ram(&mut self) -> Option<&mut [u8]> {
        Some(&mut self.ram)
    }

    fn repair(&mut self, clock: i32) {
        repair_timer(&mut self.next, clock);
        self.address &= 0x7F;
        self.voice &= 7;
        self.outputs = self.outputs.map(|output| output.clamp(-120, 105));
    }
}

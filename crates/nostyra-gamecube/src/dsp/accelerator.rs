//! The part that fetches samples from the sound memory and unpacks them.

use nostyra_core_kit::state_fields;

use crate::model::place_of;

#[derive(Default)]
pub struct Accelerator {
    pub coefficients: [i16; 16],
    format: u16,
    unknown: u16,
    start: u32,
    end: u32,
    /// The next piece: nibbles, bytes or words, as the format says.
    at: u32,
    /// The predictor's pair of coefficients, and the scale.
    head: u16,
    before: [i16; 2],
    gain: i16,
    input: u16,
    /// The end was reached. It goes on when the program sets the samples before.
    stopped: bool,
    no_copies: u16,
}

state_fields!(
    Accelerator: coefficients, format, unknown, start, end, at, head, before, gain, input,
    stopped, no_copies
);

fn half(word: &mut u32, upper: bool, value: u16) {
    *word = if upper {
        *word & 0xFFFF | u32::from(value) << 16
    } else {
        *word & !0xFFFF | u32::from(value)
    };
}

/// A byte of the memory for sounds. The GameCube's begins at 0 and is smaller than its main
/// memory, so that the same rule fits both consoles.
fn byte(memory: &[u8], at: u32) -> u8 {
    memory.get(place_of(at)).copied().unwrap_or(0)
}

impl Accelerator {
    pub fn register(&self, at: u16) -> u16 {
        match at {
            0xFFA0..=0xFFAF => self.coefficients[at as usize & 15] as u16,
            0xFFD1 => self.format,
            0xFFD2 => self.unknown,
            0xFFD4 => (self.start >> 16) as u16,
            0xFFD5 => self.start as u16,
            0xFFD6 => (self.end >> 16) as u16,
            0xFFD7 => self.end as u16,
            0xFFD8 => (self.at >> 16) as u16,
            0xFFD9 => self.at as u16,
            0xFFDA => self.head,
            0xFFDB => self.before[0] as u16,
            0xFFDC => self.before[1] as u16,
            0xFFDE => self.gain as u16,
            0xFFDF => self.input,
            0xFFED => self.no_copies,
            _ => 0,
        }
    }

    pub fn set_register(&mut self, at: u16, value: u16) {
        match at {
            0xFFA0..=0xFFAF => self.coefficients[at as usize & 15] = value as i16,
            0xFFD1 => self.format = value,
            0xFFD2 => self.unknown = value,
            0xFFD4 | 0xFFD5 => half(&mut self.start, at == 0xFFD4, value),
            0xFFD6 | 0xFFD7 => half(&mut self.end, at == 0xFFD6, value),
            0xFFD8 | 0xFFD9 => half(&mut self.at, at == 0xFFD8, value),
            0xFFDA => self.head = value,
            0xFFDB => self.before[0] = value as i16,
            0xFFDC => {
                self.before[1] = value as i16;
                self.stopped = false;
            }
            0xFFDE => self.gain = value as i16,
            0xFFDF => self.input = value,
            0xFFED => self.no_copies = value,
            _ => {}
        }
    }

    /// The piece at the present place, as it lies in memory.
    fn piece(&self, aram: &[u8]) -> u16 {
        let place = self.at & 0x7FFF_FFFF;
        let byte = |at: u32| byte(aram, at);
        match self.format & 3 {
            0 => {
                let both = byte(place >> 1);
                u16::from(if place & 1 == 0 { both >> 4 } else { both & 15 })
            }
            1 => u16::from(byte(place)),
            _ => u16::from_be_bytes([byte(place << 1), byte((place << 1) + 1)]),
        }
    }

    /// Goes on by one piece. True at the end: it begins again at the start.
    fn advance(&mut self) -> bool {
        if self.at >= self.end {
            self.at = self.start;
            return true;
        }
        self.at += 1;
        false
    }

    pub fn read_raw(&mut self, aram: &[u8]) -> (u16, bool) {
        let word = self.piece(aram);
        (word, self.advance())
    }

    pub fn write_raw(&mut self, aram: &mut [u8], value: u16) -> bool {
        let place = place_of((self.at & 0x7FFF_FFFF) << 1);
        if let Some(bytes) = aram.get_mut(place..place + 2) {
            bytes.copy_from_slice(&value.to_be_bytes());
        }
        self.advance()
    }

    /// The next sample, and whether it was the last one.
    pub fn next_sample(&mut self, aram: &[u8]) -> (i16, bool) {
        if self.stopped {
            return (0, false);
        }
        let packed = self.format & 12 == 0;
        if packed && self.at & 15 == 0 {
            // A frame of 14 samples begins with its own scale and predictor.
            self.head = byte(aram, self.at >> 1).into();
            self.at += 2;
        }
        let raw = if self.format & 4 != 0 {
            self.input
        } else {
            self.piece(aram)
        };
        let raw = match self.format & 3 {
            0 => i64::from(raw) << 60 >> 60,
            1 => i64::from(raw as i8),
            _ => i64::from(raw as i16),
        };
        let pair = (self.head >> 4 & 7) as usize * 2;
        let predicted = i64::from(self.coefficients[pair]) * i64::from(self.before[0])
            + i64::from(self.coefficients[pair + 1]) * i64::from(self.before[1]);
        let sample = if packed {
            let step = raw << (self.head & 15);
            ((step << 11) + 1024 + predicted) >> 11
        } else {
            let shift = [11, 0, 16, 16][(self.format >> 4 & 3) as usize];
            ((raw * i64::from(self.gain)) >> shift) + (predicted >> 11)
        };
        let sample = sample.clamp(-0x8000, 0x7FFF) as i16;
        self.before = [sample, self.before[0]];
        // Samples from the input register may leave the place alone.
        let ended = self.format & 12 != 4 && self.advance();
        self.stopped = ended;
        (sample, ended)
    }
}

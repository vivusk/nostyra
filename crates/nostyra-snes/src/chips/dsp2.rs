//! DSP-2: bitmap helpers of Dungeon Master.

use crate::state_codec::state_fields;

const BUFFER: usize = 512;
const COMMAND: u8 = 0;
/// Receiving the byte count of a command that has one.
const LENGTH: u8 = 1;
const DATA: u8 = 2;

pub struct Dsp2 {
    command: u8,
    stage: u8,
    transparent: u8,
    /// Pixel counts of the scaling command.
    lengths: [u8; 2],
    wanted: u16,
    received: u16,
    input: [u8; BUFFER],
    pending: u16,
    sent: u16,
    output: [u8; BUFFER],
}

state_fields!(Dsp2: command, stage, transparent, lengths, wanted, received, input, pending, sent,
    output);

impl Dsp2 {
    pub fn new() -> Box<Self> {
        Box::new(Self {
            command: 0,
            stage: COMMAND,
            transparent: 0,
            lengths: [0; 2],
            wanted: 0,
            received: 0,
            input: [0; BUFFER],
            pending: 0,
            sent: 0,
            output: [0; BUFFER],
        })
    }

    pub fn write(&mut self, value: u8) {
        if self.stage == COMMAND {
            self.command = value;
            (self.received, self.pending, self.sent) = (0, 0, 0);
            (self.stage, self.wanted) = match value {
                0x01 => (DATA, 32),
                0x03 => (DATA, 1),
                0x05 | 0x06 => (LENGTH, 1),
                0x09 => (DATA, 4),
                0x0D => (LENGTH, 2),
                _ => (COMMAND, 0),
            };
            return;
        }
        self.input[usize::from(self.received) % BUFFER] = value;
        self.received += 1;
        if self.received < self.wanted {
            return;
        }
        if self.stage == LENGTH {
            self.lengths = [self.input[0], self.input[1]];
            let count = u16::from(self.lengths[0]);
            self.wanted = match self.command {
                // Two bitmaps to overlay.
                0x05 => count * 2,
                0x06 => count,
                _ => count.div_ceil(2),
            };
            self.received = 0;
            self.stage = if self.wanted == 0 { COMMAND } else { DATA };
        } else {
            self.stage = COMMAND;
            self.run();
        }
    }

    pub fn read(&mut self) -> u8 {
        if self.pending == 0 {
            return 0xFF;
        }
        self.pending -= 1;
        let value = self.output[usize::from(self.sent) % BUFFER];
        self.sent += 1;
        value
    }

    fn run(&mut self) {
        let count = usize::from(self.lengths[0]);
        self.pending = match self.command {
            0x01 => self.draw_tile(),
            0x03 => {
                self.transparent = self.input[0] & 0x0F;
                0
            }
            0x05 => {
                for i in 0..count {
                    let (below, above) = (self.input[i], self.input[count + i]);
                    let pick = |mask: u8| {
                        let clear = (self.transparent * 0x11) & mask;
                        if above & mask == clear {
                            below & mask
                        } else {
                            above & mask
                        }
                    };
                    self.output[i] = pick(0xF0) | pick(0x0F);
                }
                count
            }
            0x06 => {
                for i in 0..count {
                    self.output[i] = self.input[count - 1 - i].rotate_left(4);
                }
                count
            }
            0x09 => {
                let word =
                    |at: usize| u32::from(u16::from_le_bytes([self.input[at], self.input[at + 1]]));
                let product = word(0) * word(2);
                self.output[..4].copy_from_slice(&product.to_le_bytes());
                4
            }
            _ => self.scale(),
        } as u16;
        self.sent = 0;
    }

    /// Eight rows of eight 4-bit pixels into a SNES tile.
    fn draw_tile(&mut self) -> usize {
        for row in 0..8 {
            let mut planes = [0u8; 4];
            for pixel in self.input[row * 4..][..4]
                .iter()
                .flat_map(|byte| [byte >> 4, byte & 15])
            {
                for (bit, plane) in planes.iter_mut().enumerate() {
                    *plane = *plane << 1 | pixel >> bit & 1;
                }
            }
            for (plane, &byte) in planes.iter().enumerate() {
                self.output[row * 2 + plane / 2 * 16 + plane % 2] = byte;
            }
        }
        32
    }

    /// Shrinks a row of pixels, with the chip's step of 2*from / (2*to + 1). It does not
    /// stretch: a longer row than the input copies whatever follows it in the buffer.
    fn scale(&mut self) -> usize {
        let (from, to) = (usize::from(self.lengths[0]), usize::from(self.lengths[1]));
        let step = if from <= to {
            1 << 16
        } else {
            (from << 17) / (2 * to + 1)
        };
        let pixel = |i: usize| {
            let from_pixel = (i * step) >> 16;
            self.input[from_pixel / 2 % BUFFER] >> (4 - from_pixel % 2 * 4) & 15
        };
        let mut row = [0u8; BUFFER];
        let bytes = to.div_ceil(2);
        for (i, byte) in row[..bytes].iter_mut().enumerate() {
            *byte = pixel(i * 2) << 4 | pixel(i * 2 + 1);
        }
        self.output = row;
        bytes
    }
}

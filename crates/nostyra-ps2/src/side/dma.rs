//! The other computer's DMA controller. Data moves when a channel starts; the channel is
//! busy for as long as the move would have taken, and then tells the processor.

use super::{Due, Side};

pub const SOUND_0: usize = 4;
pub const SOUND_1: usize = 7;
pub const TO_SERIAL: usize = 11;
pub const FROM_SERIAL: usize = 12;
pub const CHANNELS: usize = 13;

const RUNS: u32 = 1 << 24;
/// The interrupt line of all channels.
pub const LINE: u32 = 3;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Channel {
    pub madr: u32,
    pub bcr: u32,
    pub chcr: u32,
    pub tadr: u32,
}

kept!(Channel {
    madr,
    bcr,
    chcr,
    tadr
});

impl Channel {
    pub fn words(&self) -> u32 {
        let size = match self.bcr & 0xFFFF {
            0 => 0x1_0000,
            size => size,
        };
        size.saturating_mul((self.bcr >> 16).max(1))
            .min(super::MEMORY as u32 / 4)
    }

    pub fn leaves_memory(&self) -> bool {
        self.chcr & 1 != 0
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Dma {
    pub channels: [Channel; CHANNELS],
    /// Priorities and whether a channel may run; nobody waits for that here.
    control: [u32; 3],
    pub icr: [u32; 2],
    enable: [u32; 2],
}

kept!(Dma {
    channels,
    control,
    icr,
    enable
});

/// The channel and which of its registers.
fn channel_at(at: u32) -> Option<(usize, u32)> {
    let register = at >> 2 & 3;
    match at & 0xFFF0 {
        place @ 0x1080..=0x10E0 => Some(((place as usize >> 4) - 0x108, register)),
        place @ 0x1500..=0x1550 => Some(((place as usize >> 4) - 0x150 + 7, register)),
        _ => None,
    }
}

impl Side {
    pub fn read_dma(&mut self, at: u32) -> u32 {
        if let Some((number, register)) = channel_at(at) {
            let channel = self.dma.channels[number];
            return match register {
                0 => self.dma_place(number),
                1 => channel.bcr,
                2 => channel.chcr,
                _ => channel.tadr,
            };
        }
        match at & 0xFFFF {
            0x10F0 => self.dma.control[0],
            0x1570 => self.dma.control[1],
            0x10F4 => self.dma.icr[0],
            0x1574 => self.dma.icr[1],
            0x1578 => self.dma.enable[0],
            0x157C => self.dma.enable[1],
            _ => 0,
        }
    }

    /// Drivers write the two halves of a register one after the other, the count of blocks
    /// last.
    pub fn write_dma_part(&mut self, at: u32, bytes: u32, value: u32) {
        let shift = at % 4 * 8;
        let mask = match bytes {
            1 => 0xFF,
            2 => 0xFFFF,
            _ => u32::MAX,
        } << shift;
        let whole = match channel_at(at) {
            _ if mask == u32::MAX => 0,
            Some((number, 1)) => self.dma.channels[number].bcr,
            Some((number, 2)) => self.dma.channels[number].chcr,
            Some((number, 3)) => self.dma.channels[number].tadr,
            Some((number, _)) => self.dma.channels[number].madr,
            // The flags there go down where a one is written.
            None => match at & 0xFFFC {
                0x10F4 => self.dma.icr[0] & 0x00FF_FFFF,
                0x1574 => self.dma.icr[1] & 0x00FF_FFFF,
                _ => self.read_dma(at & !3),
            },
        };
        self.write_dma(at & !3, whole & !mask | value << shift & mask);
    }

    pub fn write_dma(&mut self, at: u32, value: u32) {
        if let Some((number, register)) = channel_at(at) {
            let channel = &mut self.dma.channels[number];
            match register {
                0 => channel.madr = value & 0x00FF_FFFF,
                1 => channel.bcr = value,
                3 => channel.tadr = value & 0x00FF_FFFF,
                _ => {
                    let ran = channel.chcr & RUNS != 0;
                    channel.chcr = value;
                    if value & RUNS == 0 {
                        if matches!(number, SOUND_0 | SOUND_1) {
                            self.sound_dma_done(usize::from(number == SOUND_1));
                        }
                        self.cancel(Due::Dma(number));
                    } else if !ran {
                        self.start_channel(number);
                    }
                }
            }
            return;
        }
        match at & 0xFFFF {
            0x10F0 => self.dma.control[0] = value,
            0x1570 => self.dma.control[1] = value,
            // Ones clear the flags.
            0x10F4 => {
                let flags = self.dma.icr[0] & 0x7F00_0000 & !value;
                self.dma.icr[0] = value & 0x00FF_FFFF | flags;
            }
            0x1574 => {
                let flags = self.dma.icr[1] & 0x3F00_0000 & !value;
                self.dma.icr[1] = value & 0x00FF_FFFF | flags;
            }
            0x1578 => self.dma.enable[0] = value,
            0x157C => self.dma.enable[1] = value,
            _ => {}
        }
    }

    pub fn start_channel(&mut self, number: usize) {
        self.dma.channels[number].chcr |= RUNS;
        let words = self.dma.channels[number].words();
        let time = match number {
            SOUND_0 | SOUND_1 => self.start_sound_dma(usize::from(number == SOUND_1)),
            TO_SERIAL => {
                self.serial_dma_in();
                words
            }
            FROM_SERIAL => {
                // Runs when the serial port has answers.
                return self.serial_dma_out();
            }
            _ => {
                self.note(|| format!("channel {number} is not there yet"));
                words
            }
        };
        self.plan(u64::from(time.max(16)), Due::Dma(number));
    }

    /// Where a channel is in memory now.
    fn dma_place(&mut self, number: usize) -> u32 {
        match number {
            SOUND_0 | SOUND_1 => self.sound_dma_place(usize::from(number == SOUND_1)),
            _ => self.dma.channels[number].madr,
        }
    }

    pub fn channel_done(&mut self, number: usize) {
        let channel = &self.dma.channels[number];
        if channel.chcr & RUNS == 0 {
            return;
        }
        if matches!(number, SOUND_0 | SOUND_1) {
            self.sound_dma_done(usize::from(number == SOUND_1));
        }
        let channel = &mut self.dma.channels[number];
        channel.chcr &= !(RUNS | 1 << 28);
        channel.madr = (channel.madr + channel.words() * 4) & 0x00FF_FFFF;
        channel.bcr &= 0xFFFF;
        let (half, bit) = if number < 7 {
            (0, number)
        } else {
            (1, number - 7)
        };
        if self.dma.icr[half] >> (16 + bit) & 1 != 0 {
            self.dma.icr[half] |= 1 << (24 + bit);
            self.interrupt(LINE);
        }
    }

    /// The next channel that told something; its flag goes down.
    pub fn take_channel(&mut self) -> Option<u32> {
        for (half, first, count) in [(0, 0, 7), (1, 7, 6)] {
            let flags = self.dma.icr[half] >> 24 & ((1 << count) - 1);
            if flags != 0 {
                let bit = flags.trailing_zeros();
                self.dma.icr[half] &= !(1 << (24 + bit));
                return Some(first + bit);
            }
        }
        None
    }

    /// Whether a channel's end is told.
    pub fn listen_to_channel(&mut self, number: u32, on: bool) {
        let (half, bit) = if number < 7 {
            (0, number)
        } else {
            (1, number.min(12) - 7)
        };
        self.dma.icr[0] |= 1 << 23;
        if on {
            self.dma.icr[half] |= 1 << (16 + bit);
        } else {
            self.dma.icr[half] &= !(1 << (16 + bit));
        }
    }
}

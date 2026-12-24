//! Length counter and volume envelope, which the channels have in common.

use nostyra_core_kit::state_fields;

#[derive(Default)]
pub struct Length {
    /// Counts of a full length: 64, or 256 for the wave channel.
    pub full: u16,
    pub left: u16,
    pub counting: bool,
}

state_fields!(Length: left, counting);

impl Length {
    pub fn new(full: u16) -> Self {
        Self {
            full,
            ..Self::default()
        }
    }

    pub fn set(&mut self, value: u8) {
        self.left = self.full - (u16::from(value) & (self.full - 1));
    }

    pub fn tick(&mut self, enabled: &mut bool) {
        if self.counting && self.left > 0 {
            self.left -= 1;
            *enabled &= self.left > 0;
        }
    }

    /// A write to the register that starts the channel (bit 7) and switches the counter
    /// (bit 6). `between` is true in the half of the time after a count.
    pub fn control(&mut self, value: u8, between: bool, enabled: &mut bool) {
        let starts = value & 0x80 != 0;
        let counting = value & 0x40 != 0;
        if counting && !self.counting && between && self.left > 0 {
            self.left -= 1;
            *enabled &= self.left > 0;
        }
        self.counting = counting;
        if starts && self.left == 0 {
            self.left = self.full - u16::from(counting && between);
        }
    }
}

#[derive(Default)]
pub struct Envelope {
    register: u8,
    pub volume: u8,
    timer: u8,
    /// Still changing: it stops at either end.
    active: bool,
}

state_fields!(Envelope: register, volume, timer, active);

impl Envelope {
    /// For states from damaged files.
    pub fn repair(&mut self) {
        self.volume &= 0xF;
    }

    /// The converter runs unless volume and direction are all zero.
    pub fn converter_on(&self) -> bool {
        self.register & 0xF8 != 0
    }

    fn period(&self) -> u8 {
        self.register & 7
    }

    fn rises(&self) -> bool {
        self.register & 8 != 0
    }

    pub fn write(&mut self, value: u8, playing: bool) {
        // Changing the register while a note plays moves the volume in odd ways, which some
        // games use to set it.
        if playing {
            let mut volume = self.volume;
            if self.period() == 0 && self.active {
                volume = volume.wrapping_add(1);
            } else if !self.rises() {
                volume = volume.wrapping_add(2);
            }
            if (self.register ^ value) & 8 != 0 {
                volume = 16u8.wrapping_sub(volume);
            }
            self.volume = volume & 0xF;
        }
        self.register = value;
    }

    pub fn start(&mut self) {
        self.volume = self.register >> 4;
        self.timer = self.reload();
        self.active = true;
    }

    fn reload(&self) -> u8 {
        if self.period() == 0 {
            8
        } else {
            self.period()
        }
    }

    pub fn tick(&mut self) {
        if self.timer > 1 {
            self.timer -= 1;
            return;
        }
        self.timer = self.reload();
        if self.period() == 0 || !self.active {
            return;
        }
        match (self.rises(), self.volume) {
            (true, 0..15) => self.volume += 1,
            (false, 1..) => self.volume -= 1,
            _ => self.active = false,
        }
    }
}

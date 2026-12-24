//! The Game Boy Camera's registers. Without a camera it always sees an even grey, which the
//! chip's dither pattern turns into a picture.

use nostyra_core_kit::state_fields;

const REGISTERS: usize = 0x36;
/// Where a photo lands in RAM bank 0: 16 x 14 tiles.
const PHOTO: usize = 0x100;
const WIDTH: usize = 128;
const HEIGHT: usize = 112;
/// Brightness of the grey, between the darkest and the lightest the sensor tells apart.
const GREY: u8 = 0x90;

pub struct Camera {
    registers: [u8; REGISTERS],
    /// The photo is ready at this time; 0 if none is being taken.
    ready: u64,
}

state_fields!(Camera: registers, ready);

impl Default for Camera {
    fn default() -> Self {
        Self {
            registers: [0; REGISTERS],
            ready: 0,
        }
    }
}

impl Camera {
    pub fn is_busy(&self) -> bool {
        self.ready != 0
    }

    fn finish(&mut self, clock: u64) {
        if clock >= self.ready {
            self.ready = 0;
            self.registers[0] &= !1;
        }
    }

    /// A register, or RAM (`None`), which cannot be read while a photo is taken.
    pub fn read(&mut self, register: Option<u16>, clock: u64) -> u8 {
        self.finish(clock);
        match register {
            Some(0) => self.registers[0],
            _ => 0,
        }
    }

    pub fn write(&mut self, register: u16, value: u8, ram: &mut [u8], clock: u64) {
        self.finish(clock);
        let Some(slot) = self.registers.get_mut(usize::from(register)) else {
            return;
        };
        *slot = value;
        if register == 0 {
            *slot &= 7;
            if value & 1 != 0 && !self.is_busy() {
                let exposure = u64::from(self.registers[2]) << 8 | u64::from(self.registers[3]);
                let extra = if self.registers[1] & 0x80 != 0 {
                    0
                } else {
                    512
                };
                self.ready = clock + 4 * (32_446 + extra + 16 * exposure);
                self.take_photo(ram);
            }
        }
    }

    fn take_photo(&self, ram: &mut [u8]) {
        let Some(photo) = ram.get_mut(PHOTO..PHOTO + WIDTH * HEIGHT / 4) else {
            return;
        };
        photo.fill(0);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let limits = 6 + 3 * (y % 4 * 4 + x % 4);
                let darker = self.registers[limits..limits + 3]
                    .iter()
                    .filter(|&&limit| GREY < limit)
                    .count();
                let row = 2 * (y / 8 * WIDTH + x / 8 * 8 + y % 8);
                let bit = 0x80 >> (x % 8);
                photo[row] |= if darker & 1 != 0 { bit } else { 0 };
                photo[row + 1] |= if darker & 2 != 0 { bit } else { 0 };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_takes_time_and_is_dithered() {
        let (mut camera, mut ram) = (Camera::default(), [0xAA; 0x2000]);
        for i in 6..0x36 {
            // One pixel in 16 darker than the rest.
            camera.write(i, if i < 9 { 0xFF } else { 0x80 }, &mut ram, 0);
        }
        camera.write(0, 1, &mut ram, 1000);
        assert!(camera.is_busy());
        assert_eq!(camera.read(Some(0), 2000), 1);
        assert_eq!(camera.read(Some(0), 200_000), 0);
        assert!(!camera.is_busy());
        assert_eq!(ram[0x100..0x104], [0x88, 0x88, 0, 0]);
        assert_eq!([ram[0xFF], ram[0xEFF], ram[0xF00]], [0xAA, 0, 0xAA]);
    }
}

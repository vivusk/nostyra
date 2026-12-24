//! The MBC7's tilt sensor and its EEPROM, a 93LC56 on four wires.
//!
//! Its words lie in the `.srm` file with the upper byte first, as mGBA has them.
//!
//! libretro pads have no sensor the kit could pass on, so the D-pad tilts the console.

use nostyra_core_kit::state_fields;

const LEVEL: u16 = 0x81D0;
/// How far one g moves the reading.
const TILTED: u16 = 0x70;
const ERASED: u16 = 0x8000;
const SELECT: u8 = 0x80;
const CLOCK: u8 = 0x40;
const DATA_IN: u8 = 0x02;

pub struct TiltSensor {
    /// Where the console leans now, and when the game last asked.
    pub x: u16,
    pub y: u16,
    latched_x: u16,
    latched_y: u16,
    latch_ready: bool,
    pins: u8,
    data_out: bool,
    writable: bool,
    /// Bits of the command so far, with the start bit on top.
    command: u32,
    /// Word being shifted out, and how many bits are left.
    output: u16,
    output_bits: u8,
}

state_fields!(TiltSensor: x, y, latched_x, latched_y, latch_ready, pins, data_out, writable,
    command, output, output_bits);

impl Default for TiltSensor {
    fn default() -> Self {
        Self {
            x: LEVEL,
            y: LEVEL,
            latched_x: ERASED,
            latched_y: ERASED,
            latch_ready: false,
            pins: 0,
            data_out: true,
            writable: false,
            command: 0,
            output: 0,
            output_bits: 0,
        }
    }
}

impl TiltSensor {
    /// -1, 0 or 1 per axis; positive is left and up, as the sensor counts.
    pub fn tilt(&mut self, x: i8, y: i8) {
        let reading = |lean: i8| LEVEL.wrapping_add_signed(i16::from(lean) * TILTED as i16);
        (self.x, self.y) = (reading(x), reading(y));
    }

    pub fn read(&self, address: u16) -> u8 {
        if address >= 0xB000 {
            return 0xFF;
        }
        match address >> 4 & 0xF {
            2 => self.latched_x as u8,
            3 => (self.latched_x >> 8) as u8,
            4 => self.latched_y as u8,
            5 => (self.latched_y >> 8) as u8,
            6 => 0,
            8 => self.pins & (SELECT | CLOCK | DATA_IN) | u8::from(self.data_out),
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, address: u16, value: u8, eeprom: &mut [u8]) {
        if address >= 0xB000 {
            return;
        }
        match address >> 4 & 0xF {
            0 if value == 0x55 => {
                (self.latched_x, self.latched_y) = (ERASED, ERASED);
                self.latch_ready = true;
            }
            1 if value == 0xAA && self.latch_ready => {
                (self.latched_x, self.latched_y) = (self.x, self.y);
                self.latch_ready = false;
            }
            8 => self.set_pins(value, eeprom),
            _ => {}
        }
    }

    fn set_pins(&mut self, pins: u8, eeprom: &mut [u8]) {
        let rising = pins & !self.pins;
        self.pins = pins;
        if pins & SELECT == 0 {
            (self.command, self.output_bits, self.data_out) = (0, 0, true);
        } else if rising & CLOCK != 0 {
            self.shift(pins & DATA_IN != 0, eeprom);
        }
    }

    fn shift(&mut self, bit: bool, eeprom: &mut [u8]) {
        if self.output_bits > 0 {
            // Only a damaged state has more than a word's.
            self.output_bits = self.output_bits.min(16) - 1;
            self.data_out = self.output >> self.output_bits & 1 != 0;
            return;
        }
        // Zeros before the start bit do not count.
        self.command = self.command << 1 | u32::from(bit);
        // Start bit, two bits of command, eight of address; writes add a word.
        match self.command {
            0x400..=0x7FF => {
                let word = 2 * usize::from(self.command as u8 & 0x7F);
                match self.command >> 6 & 0xF {
                    0b0000 => self.finish(|s| s.writable = false),
                    0b0011 => self.finish(|s| s.writable = true),
                    0b0010 if self.writable => {
                        eeprom.fill(0xFF);
                        self.finish(|_| {});
                    }
                    0b1000..=0b1011 => {
                        self.output = u16::from_be_bytes([eeprom[word], eeprom[word + 1]]);
                        self.finish(|s| (s.output_bits, s.data_out) = (16, false));
                    }
                    0b1100..=0b1111 if self.writable => {
                        eeprom[word..word + 2].fill(0xFF);
                        self.finish(|_| {});
                    }
                    _ => {}
                }
            }
            0x400_0000..=0x7FF_FFFF => {
                let value = (self.command as u16).to_be_bytes();
                let word = 2 * (self.command as usize >> 16 & 0x7F);
                if self.writable && self.command >> 24 & 3 == 1 {
                    eeprom[word..word + 2].copy_from_slice(&value);
                } else if self.writable && self.command >> 22 & 0xF == 1 {
                    for word in eeprom.as_chunks_mut::<2>().0 {
                        word.copy_from_slice(&value);
                    }
                }
                self.finish(|_| {});
            }
            _ => {}
        }
    }

    /// Ready for the next command; writes take no time here.
    fn finish(&mut self, effect: impl FnOnce(&mut Self)) {
        self.command = 0;
        self.data_out = true;
        effect(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(chip: &mut TiltSensor, eeprom: &mut [u8], bits: u32, count: u32) {
        for i in (0..count).rev() {
            let data = SELECT | if bits >> i & 1 != 0 { DATA_IN } else { 0 };
            chip.write(0xA080, data, eeprom);
            chip.write(0xA080, data | CLOCK, eeprom);
        }
    }

    fn receive(chip: &mut TiltSensor, eeprom: &mut [u8]) -> u16 {
        (0..16).fold(0, |word, _| {
            chip.write(0xA080, SELECT, eeprom);
            chip.write(0xA080, SELECT | CLOCK, eeprom);
            word << 1 | u16::from(chip.read(0xA080) & 1)
        })
    }

    #[test]
    fn eeprom_keeps_words_once_writing_is_allowed() {
        let (mut chip, mut eeprom) = (TiltSensor::default(), [0xFF; 256]);
        let write = (0b101 << 8 | 5) << 16 | 0xBEEF;
        send(&mut chip, &mut eeprom, write, 27);
        assert_eq!(eeprom, [0xFF; 256]);
        chip.write(0xA080, 0, &mut eeprom);
        send(&mut chip, &mut eeprom, 0b100_1100_0000, 11);
        chip.write(0xA080, 0, &mut eeprom);
        send(&mut chip, &mut eeprom, write, 27);
        assert_eq!(eeprom[10..12], [0xBE, 0xEF], "as in mGBA's files");
        chip.write(0xA080, 0, &mut eeprom);
        send(&mut chip, &mut eeprom, 0b110 << 8 | 5, 11);
        assert_eq!(chip.read(0xA080) & 1, 0, "a zero comes before the word");
        assert_eq!(receive(&mut chip, &mut eeprom), 0xBEEF);
    }

    #[test]
    fn tilt_is_latched_in_two_steps() {
        let mut chip = TiltSensor::default();
        chip.tilt(1, -1);
        chip.write(0xA010, 0xAA, &mut []);
        assert_eq!([chip.read(0xA020), chip.read(0xA030)], [0x00, 0x80]);
        chip.write(0xA000, 0x55, &mut []);
        chip.write(0xA010, 0xAA, &mut []);
        assert_eq!([chip.read(0xA020), chip.read(0xA030)], [0x40, 0x82]);
        assert_eq!([chip.read(0xA040), chip.read(0xA050)], [0x60, 0x81]);
    }
}

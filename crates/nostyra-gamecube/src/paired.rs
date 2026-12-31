//! Quantized loads and stores (`psq_l`, `psq_st`).

use crate::console::Console;
use crate::float::store_single;

/// Two to the power of a scale field, a signed six-bit number.
pub fn scale(field: u32) -> f32 {
    let exponent = ((field & 0x3F) as i32) << 26 >> 26;
    f32::from_bits(((127 + exponent) as u32) << 23)
}

/// One divided by that, which is exact.
pub fn inverse_scale(field: u32) -> f32 {
    let exponent = ((field & 0x3F) as i32) << 26 >> 26;
    f32::from_bits(((127 - exponent) as u32) << 23)
}

impl Console {
    fn unquantize(&mut self, at: u32, kind: u32, scale: f32) -> (f64, u32) {
        match kind {
            4 => (f64::from(f32::from(self.read8(at)) * scale), 1),
            5 => (f64::from(f32::from(self.read16(at)) * scale), 2),
            6 => (f64::from(f32::from(self.read8(at) as i8) * scale), 1),
            7 => (f64::from(f32::from(self.read16(at) as i16) * scale), 2),
            _ => (f64::from(f32::from_bits(self.read32(at))), 4),
        }
    }

    pub fn load_quantized(&mut self, d: usize, at: u32, one: bool, gqr: usize) {
        let format = self.cpu.gqr[gqr] >> 16;
        let (kind, scale) = (format & 7, inverse_scale(format >> 8));
        let (first, bytes) = self.unquantize(at, kind, scale);
        let second = if one {
            1.0
        } else {
            self.unquantize(at.wrapping_add(bytes), kind, scale).0
        };
        self.cpu.ps[d] = [first, second];
    }

    fn quantize(&mut self, at: u32, value: f64, kind: u32, scale: f32) -> u32 {
        let scaled = value as f32 * scale;
        match kind {
            4 => self.write8(at, scaled as u8),
            5 => self.write16(at, scaled as u16),
            6 => self.write8(at, scaled as i8 as u8),
            7 => self.write16(at, scaled as i16 as u16),
            _ => self.write32(at, store_single(value)),
        }
        match kind {
            4 | 6 => 1,
            5 | 7 => 2,
            _ => 4,
        }
    }

    pub fn store_quantized(&mut self, s: usize, at: u32, one: bool, gqr: usize) {
        let format = self.cpu.gqr[gqr];
        let (kind, scale) = (format & 7, scale(format >> 8));
        let [first, second] = self.cpu.ps[s];
        let bytes = self.quantize(at, first, kind, scale);
        if !one {
            self.quantize(at.wrapping_add(bytes), second, kind, scale);
        }
    }
}

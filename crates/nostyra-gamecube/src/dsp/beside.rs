//! What an instruction does beside its calculation: loads, stores and steps of the address
//! registers. They see the registers as they were before the calculation.

use super::bus::Bus;
use super::core::Core;

/// Loads that reach their registers after the calculation: register and value. No
/// register 0 is ever loaded here.
pub type Loaded = [(u8, u16); 2];
const NOTHING: Loaded = [(0, 0); 2];

impl Core {
    #[inline(always)]
    pub fn beside(&mut self, bus: &mut Bus, code: u16) -> Loaded {
        let n = (code & 3) as usize;
        match code >> 4 {
            0 => {
                match code >> 2 {
                    1 => self.step(n, -1),
                    2 => self.step(n, 1),
                    3 => self.step_by_index(n),
                    _ => {}
                }
                NOTHING
            }
            1 => {
                let value = self.source(n);
                [(0x18 + (code >> 2 & 3) as u8, value), (0, 0)]
            }
            2 | 3 => {
                let value = self.source((code >> 3 & 3) as usize);
                self.write(bus, self.ar[n], value);
                self.go_on(n, code & 4 != 0);
                NOTHING
            }
            4..=7 => {
                let value = self.read(bus, self.ar[n]);
                self.go_on(n, code & 4 != 0);
                [(0x18 + (code >> 3 & 7) as u8, value), (0, 0)]
            }
            8..=11 => {
                let value = self.middle_held((code & 1) as usize);
                let (from, to) = if code & 2 != 0 { (3, 0) } else { (0, 3) };
                let loaded = self.read(bus, self.ar[from]);
                self.write(bus, self.ar[to], value);
                self.go_on(0, code & 4 != 0);
                self.go_on(3, code & 8 != 0);
                [(0x18 + (code >> 4 & 3) as u8, loaded), (0, 0)]
            }
            _ => {
                // Two at once: beside the fourth address register only the first two can
                // stand for a whole auxiliary accumulator.
                let (at, first, second) = if n == 3 {
                    let to = (code >> 4 & 1) as u8;
                    ((code >> 5 & 1) as usize, 0x1A + to, 0x18 + to)
                } else {
                    let half = |bit: u16| (code >> bit & 1) as u8 * 2;
                    (n, 0x18 + half(5), 0x19 + half(4))
                };
                let one = self.read(bus, self.ar[at]);
                let other = self.read(bus, self.ar[3]);
                self.go_on(at, code & 4 != 0);
                self.go_on(3, code & 8 != 0);
                [(first, one), (second, other)]
            }
        }
    }

    #[inline(always)]
    pub fn finish(&mut self, loaded: Loaded) {
        for (register, value) in loaded {
            if register != 0 {
                self.put_register(register as usize, value);
            }
        }
    }

    /// The lower and the middle parts of the accumulators.
    fn source(&self, n: usize) -> u16 {
        if n < 2 {
            self.ac[n] as u16
        } else {
            self.middle_held(n & 1)
        }
    }

    fn go_on(&mut self, n: usize, by_index: bool) {
        if by_index {
            self.step_by_index(n);
        } else {
            self.step(n, 1);
        }
    }
}

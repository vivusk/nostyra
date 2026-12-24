//! The controller ports, with the Four Score adapter for four players.

use nostyra_core_kit::state_fields;

#[derive(Default)]
pub struct Controllers {
    /// What each port sends, lowest bit first: a controller, or with the adapter two of
    /// them and its signature. Not part of the state: it comes from the frontend.
    pub held: [u32; 2],
    shift: [u32; 2],
    strobe: bool,
}

state_fields!(Controllers: shift, strobe);

/// The adapter's signature after its two controllers.
const SIGNATURES: [u32; 2] = [0x08 << 16, 0x04 << 16];

impl Controllers {
    /// Buttons in the order of the hardware: A, B, Select, Start, up, down, left, right.
    pub fn hold(&mut self, pads: [u8; 4], four_players: bool) {
        // After its bits a controller sends ones.
        self.held = std::array::from_fn(|port| {
            let own = u32::from(pads[port]);
            if four_players {
                own | u32::from(pads[port + 2]) << 8 | SIGNATURES[port] | 0xFF00_0000
            } else {
                own | 0xFFFF_FF00
            }
        });
    }

    pub fn write(&mut self, value: u8) {
        let strobe = value & 1 != 0;
        if self.strobe || strobe {
            self.shift = self.held;
        }
        self.strobe = strobe;
    }

    pub fn read(&mut self, port: usize) -> u8 {
        if self.strobe {
            return self.held[port] as u8 & 1;
        }
        let bit = self.shift[port] as u8 & 1;
        self.shift[port] = self.shift[port] >> 1 | 0x8000_0000;
        bit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(controllers: &mut Controllers, port: usize) -> u32 {
        controllers.write(1);
        controllers.write(0);
        (0..32).fold(0, |bits, i| bits | u32::from(controllers.read(port)) << i)
    }

    #[test]
    fn one_controller_per_port() {
        let mut controllers = Controllers::default();
        controllers.hold([0x81, 0x42, 0xFF, 0xFF], false);
        assert_eq!(read_all(&mut controllers, 0), 0xFFFF_FF81);
        assert_eq!(read_all(&mut controllers, 1), 0xFFFF_FF42);
        controllers.write(1);
        assert_eq!([controllers.read(0), controllers.read(0)], [1, 1]);
    }

    #[test]
    fn four_score_sends_two_and_its_signature() {
        let mut controllers = Controllers::default();
        controllers.hold([0x01, 0x02, 0x04, 0x08], true);
        assert_eq!(read_all(&mut controllers, 0), 0xFF08_0401);
        assert_eq!(read_all(&mut controllers, 1), 0xFF04_0802);
    }
}

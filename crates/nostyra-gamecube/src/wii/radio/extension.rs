//! What is plugged into a remote: the Nunchuk. After WiiBrew, "Wiimote/Extension Controllers"
//! and "Nunchuck".

use super::remote::gravity;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nunchuk {
    pub c: bool,
    pub z: bool,
    /// Right and up, from -1 to 1.
    pub stick: [f32; 2],
    /// In g: right, forward, up.
    pub acceleration: [f32; 3],
}

impl Default for Nunchuk {
    fn default() -> Self {
        Self {
            c: false,
            z: false,
            stick: [0.0; 2],
            acceleration: [0.0, 0.0, 1.0],
        }
    }
}

/// How far the stick goes from its middle at 128.
const STICK: f32 = 100.0;
const IDENTITY: [u8; 6] = [0, 0, 0xA4, 0x20, 0, 0];

/// The registers of whatever is plugged in.
#[derive(Clone)]
pub struct Registers {
    pub memory: [u8; 0x100],
}

impl Default for Registers {
    fn default() -> Self {
        let mut memory = [0; 0x100];
        memory[0xFA..].copy_from_slice(&IDENTITY);
        let calibration = calibration();
        memory[0x20..0x30].copy_from_slice(&calibration);
        memory[0x30..0x40].copy_from_slice(&calibration);
        Self { memory }
    }
}

/// How strong nothing and 1 g are, then the ends and the middle of the stick, and two sums. As
/// games read it: see `docs/system-architecture.md`.
fn calibration() -> [u8; 16] {
    let ends = [128 + STICK as u8, 128 - STICK as u8, 128];
    let mut block = [0; 16];
    block[..3].fill((gravity(0.0) >> 2) as u8);
    block[4..7].fill((gravity(1.0) >> 2) as u8);
    block[8..11].copy_from_slice(&ends);
    block[11..14].copy_from_slice(&ends);
    let sum = block[..14].iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
    block[14] = sum.wrapping_add(0x55);
    block[15] = sum.wrapping_add(0xAA);
    block
}

impl Registers {
    /// Puts what the Nunchuk measures where the remote reads it.
    pub fn measure(&mut self, nunchuk: &Nunchuk) -> [u8; 6] {
        let stick = nunchuk
            .stick
            .map(|by| (128.0 + by.clamp(-1.0, 1.0) * STICK) as u8);
        let [x, y, z] = nunchuk.acceleration.map(gravity);
        let buttons = u8::from(!nunchuk.c) << 1 | u8::from(!nunchuk.z);
        let low = (z & 3) << 6 | (y & 3) << 4 | (x & 3) << 2;
        let high = [x, y, z].map(|by| (by >> 2) as u8);
        let data = [
            stick[0],
            stick[1],
            high[0],
            high[1],
            high[2],
            low as u8 | buttons,
        ];
        self.memory[8..14].copy_from_slice(&data);
        self.memory[..6].copy_from_slice(&data);
        data
    }
}

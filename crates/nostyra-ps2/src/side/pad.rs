//! A pad with two sticks, two motors and buttons that tell how hard they are pressed.

/// What tells its kind while it is being set up.
const SETTING_UP: u8 = 0xF3;

#[derive(Clone, PartialEq, Debug)]
pub struct Pad {
    sticks: bool,
    locked: bool,
    setting_up: bool,
    /// Which parts of its state it sends, a bit each: buttons, sticks, pressures.
    mask: [u8; 3],
    /// What the bytes behind the command mean for the motors.
    motors: [u8; 6],
    /// How strongly the small and the big motor run.
    pub rumble: [u8; 2],
}

kept!(Pad {
    sticks,
    locked,
    setting_up,
    mask,
    motors,
    rumble
});

impl Default for Pad {
    fn default() -> Self {
        Self {
            sticks: false,
            locked: false,
            setting_up: false,
            mask: [0x3F, 0, 0],
            motors: [0xFF; 6],
            rumble: [0; 2],
        }
    }
}

impl Pad {
    fn kind(&self) -> u8 {
        match (self.setting_up, self.sticks) {
            (true, _) => SETTING_UP,
            (_, false) => 0x41,
            // Two bytes of buttons, four of the sticks, twelve pressures.
            _ if self.mask == [0xFF, 0xFF, 0x03] => 0x79,
            _ => 0x73,
        }
    }

    /// The answer to a whole exchange: as many bytes as were sent.
    pub fn answer(&mut self, sent: &[u8], buttons: u16, sticks: [u8; 4]) -> Option<Vec<u8>> {
        let command = *sent.get(1)?;
        let byte = |i: usize| sent.get(i).copied().unwrap_or(0);
        let mut out = vec![0xFF, self.kind(), 0x5A];
        match command {
            0x42 | 0x43 if command == 0x42 || !self.setting_up => {
                out.extend(buttons.to_le_bytes());
                if self.kind() != 0x41 {
                    out.extend(sticks);
                }
                if self.kind() == 0x79 {
                    out.extend(pressures(buttons));
                }
                if command == 0x42 {
                    self.move_motors(&sent[3.min(sent.len())..]);
                } else {
                    self.setting_up = byte(3) == 1;
                }
            }
            0x43 => {
                out.extend([0; 6]);
                self.setting_up = byte(3) == 1;
            }
            _ if !self.setting_up => {
                out.extend([0xFF; 6]);
            }
            0x40 => out.extend([0, 0, 2, 0, 0, 0x5A]),
            0x41 => {
                let mask = if self.sticks { self.mask } else { [0; 3] };
                out.extend(mask);
                out.extend([0, 0, 0x5A]);
            }
            0x44 => {
                self.sticks = byte(3) == 1;
                self.locked = byte(4) == 3;
                out.extend([0; 6]);
            }
            0x45 => out.extend([3, 2, u8::from(self.sticks), 2, 1, 0]),
            0x46 => out.extend(if byte(3) == 0 {
                [0, 0, 1, 2, 0, 0x0A]
            } else {
                [0, 0, 1, 1, 1, 0x14]
            }),
            0x47 => out.extend([0, 0, 2, 0, 1, 0]),
            0x4C => out.extend([0, 0, 0, if byte(3) == 0 { 4 } else { 7 }, 0, 0]),
            0x4D => {
                out.extend(self.motors);
                self.motors = std::array::from_fn(|i| byte(3 + i));
            }
            0x4F => {
                self.mask = std::array::from_fn(|i| byte(3 + i));
                out.extend([0, 0, 0, 0, 0, 0x5A]);
            }
            _ => out.extend([0; 6]),
        }
        out.truncate(sent.len());
        Some(out)
    }

    fn move_motors(&mut self, values: &[u8]) {
        for (place, value) in self.motors.iter().zip(values) {
            match place {
                0 => self.rumble[0] = if value & 1 != 0 { 0xFF } else { 0 },
                1 => self.rumble[1] = *value,
                _ => {}
            }
        }
    }
}

/// How hard each button is pressed: all or nothing.
fn pressures(buttons: u16) -> [u8; 12] {
    // Right, left, up, down, triangle, circle, cross, square, L1, R1, L2, R2.
    [5, 7, 4, 6, 12, 13, 14, 15, 10, 11, 8, 9].map(
        |bit| {
            if buttons >> bit & 1 == 0 {
                0xFF
            } else {
                0
            }
        },
    )
}

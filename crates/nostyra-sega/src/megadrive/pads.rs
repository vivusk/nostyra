//! Controllers and the boxes that connect more of them.

use nostyra_core_kit::state_fields;

use crate::pads::*;

/// Buttons as bits: up, down, left, right, B, C, A, Start, then Z, Y, X, Mode.
const PLACES: [(u16, u16); 12] = [
    (PAD_UP, 0x001),
    (PAD_DOWN, 0x002),
    (PAD_LEFT, 0x004),
    (PAD_RIGHT, 0x008),
    (PAD_B, 0x010),
    (PAD_A, 0x020),
    (PAD_Y, 0x040),
    (PAD_START, 0x080),
    (PAD_R, 0x100),
    (PAD_X, 0x200),
    (PAD_L, 0x400),
    (PAD_SELECT, 0x800),
];

/// The line a program switches to see more buttons, TH, and the other one, TR.
const TH: u8 = 0x40;
const TR: u8 = 0x20;
/// Clocks without a change of TH after which a six-button controller starts over.
const PAUSE: i32 = 12_000 * 7;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Plugged {
    #[default]
    Nothing,
    /// The number of the player, and whether the controller has six buttons.
    Pad(u8, bool),
    /// Four controllers, starting with this player.
    TeamPlayer(u8, bool),
    /// Half of the 4-Way Play, which takes both ports.
    FourWayFirst,
    FourWaySecond,
}

/// All players' buttons.
#[derive(Clone, Copy, Default)]
pub struct Players {
    buttons: [u16; 8],
}

impl Players {
    pub fn new(pads: &[u16; 8]) -> Self {
        let bits = |pad: u16| {
            PLACES
                .iter()
                .filter(|(button, _)| pad & button != 0)
                .fold(0, |bits, (_, bit)| bits | bit)
        };
        Self {
            buttons: pads.map(bits),
        }
    }

    /// The two controllers on a cartridge with ports: first the upper byte of the word.
    pub fn j_cart(&self, high: bool) -> [u8; 2] {
        let line = if high { TH } else { 0 };
        [self.pad(3, high, 0), self.pad(2, high, 0) | line]
    }

    /// A controller's seven lines; `step` counts how often TH fell.
    fn pad(&self, player: u8, high: bool, step: u8) -> u8 {
        let buttons = self.buttons[usize::from(player & 7)];
        let low = buttons as u8;
        let pressed = match (step, high) {
            (3, true) => low & 0x30 | (buttons >> 8) as u8 & 0xF,
            (3, false) => low >> 2 & 0x30 | 0x0F,
            (4, false) => low >> 2 & 0x30,
            (_, true) => low & 0x3F,
            // Left and right together tell that a controller is there.
            (_, false) => low >> 2 & 0x30 | low & 3 | 0x0C,
        };
        !pressed & 0x3F
    }
}

/// One of the two controller ports, or the one at the back.
#[derive(Clone, Default)]
pub struct Port {
    pub plugged: Plugged,
    data: u8,
    direction: u8,
    serial: u8,
    /// How often TH fell, and when it last changed.
    step: u8,
    changed_at: i32,
}

state_fields!(Port: data, direction, serial, step, changed_at);

impl Port {
    pub fn reset(&mut self) {
        *self = Self {
            plugged: self.plugged,
            ..Self::default()
        };
    }

    pub fn rebase(&mut self, clocks: i32) {
        // Longer ago makes no difference.
        self.changed_at = self.changed_at.saturating_sub(clocks).max(-2 * PAUSE);
    }

    /// The level of the lines as the program set them; the others are high.
    fn output(&self) -> u8 {
        self.data | !self.direction
    }

    pub fn write_data(&mut self, value: u8, now: i32) {
        let old = self.output();
        self.data = value;
        self.lines_changed(old, now);
    }

    pub fn write_direction(&mut self, value: u8, now: i32) {
        let old = self.output();
        self.direction = value;
        self.lines_changed(old, now);
    }

    pub fn direction(&self) -> u8 {
        self.direction
    }

    pub fn serial(&self) -> u8 {
        self.serial
    }

    pub fn write_serial(&mut self, value: u8) {
        self.serial = value & 0xF8;
    }

    fn lines_changed(&mut self, old: u8, now: i32) {
        let new = self.output();
        match self.plugged {
            Plugged::Pad(..) if (old ^ new) & TH != 0 => {
                self.step = self.step_at(old, now);
                self.changed_at = now;
                if new & TH == 0 {
                    self.step = (self.step + 1).min(5);
                }
            }
            Plugged::TeamPlayer(..) => {
                // TH high starts over, every change of TR goes on.
                if new & TH != 0 {
                    self.step = 0;
                } else if (old ^ new) & (TH | TR) != 0 {
                    self.step = (self.step + 1).min(30);
                }
            }
            _ => {}
        }
    }

    /// How often TH fell; a pause makes the controller forget all but the current level.
    fn step_at(&self, output: u8, now: i32) -> u8 {
        if now.saturating_sub(self.changed_at) > PAUSE {
            u8::from(output & TH == 0)
        } else {
            self.step
        }
    }

    /// `other` is what the second port puts out, which chooses a player on the 4-Way Play.
    pub fn read(&self, players: &Players, other: u8, now: i32) -> u8 {
        let output = self.output();
        let high = output & TH != 0;
        let step = self.step_at(output, now);
        let input = match self.plugged {
            Plugged::Nothing | Plugged::FourWaySecond => 0x3F,
            Plugged::Pad(player, six) => players.pad(player, high, if six { step } else { 0 }),
            Plugged::TeamPlayer(first, six) => self.team_player(players, first, six, output),
            Plugged::FourWayFirst => match other >> 4 & 7 {
                player @ 0..4 => players.pad(player, high, 0),
                // The box answers here to say that it is there.
                _ => 0x3C,
            },
        };
        self.data & (self.direction | 0x80) | (input | TH) & !self.direction & 0x7F
    }

    /// Sega's box sends four bits at a time: its name, the kinds of the four controllers,
    /// then their buttons.
    fn team_player(&self, players: &Players, first: u8, six: bool, output: u8) -> u8 {
        // It confirms each step on TL.
        let ready = (output & TR) >> 1;
        let value = match self.step {
            0 => 0x3,
            1 => 0xF,
            2 | 3 => 0,
            4..=7 => u8::from(six),
            step => {
                let per_player = if six { 3 } else { 2 };
                let at = step - 8;
                let player = first + at / per_player;
                if player >= first + 4 {
                    0xF
                } else {
                    let buttons = players.buttons[usize::from(player & 7)];
                    !(buttons >> (at % per_player * 4)) as u8 & 0xF
                }
            }
        };
        if self.step == 0 {
            return value | 0x30;
        }
        value | ready | output & TR
    }
}

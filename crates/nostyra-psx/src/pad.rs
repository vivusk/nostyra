//! Controllers, and the port with a controller and a memory card in it.

use nostyra_core_kit::state_fields;

use crate::card::Card;

const PAD_ADDRESS: u8 = 1;
const CARD_ADDRESS: u8 = 0x81;
const POLL: u8 = b'B';

pub struct Pad {
    /// One bit per button, 0 while it is pressed.
    pub buttons: u16,
    step: u8,
}
state_fields!(Pad: buttons, step);

impl Pad {
    fn new() -> Self {
        Self {
            buttons: 0xFFFF,
            step: 0,
        }
    }

    fn exchange(&mut self, sent: u8) -> (u8, bool) {
        let step = self.step;
        self.step = step.saturating_add(1);
        let [low, high] = self.buttons.to_le_bytes();
        match step {
            1 => (0x41, sent == POLL),
            2 => (0x5A, true),
            3 => (low, true),
            4 => (high, false),
            _ => (0xFF, false),
        }
    }
}

/// Who listens.
mod target {
    pub const NOBODY: u8 = 0;
    pub const PAD: u8 = 1;
    pub const CARD: u8 = 2;
    /// Somebody who is not here was addressed.
    pub const LOST: u8 = 3;
}

pub struct Port {
    pub pad: Pad,
    pub card: Card,
    target: u8,
}
state_fields!(Port: pad, card, target);

impl Port {
    pub fn new() -> Self {
        Self {
            pad: Pad::new(),
            card: Card::new(),
            target: target::NOBODY,
        }
    }

    /// The console is done with the port.
    pub fn rest(&mut self) {
        self.target = target::NOBODY;
        self.pad.step = 0;
        self.card.rest();
    }

    /// Exchanges a byte. The second value says whether somebody waits for another one.
    pub fn exchange(&mut self, sent: u8) -> (u8, bool) {
        let (answer, goes_on) = match self.target {
            target::NOBODY => {
                self.target = match sent {
                    PAD_ADDRESS => target::PAD,
                    CARD_ADDRESS => target::CARD,
                    _ => target::LOST,
                };
                self.pad.step = 1;
                self.card.start();
                (0xFF, self.target != target::LOST)
            }
            target::PAD => self.pad.exchange(sent),
            target::CARD => self.card.exchange(sent),
            _ => (0xFF, false),
        };
        if !goes_on {
            self.target = target::LOST;
        }
        (answer, goes_on)
    }

    /// Whether the next answer takes longer than others.
    pub fn is_slow(&self) -> bool {
        self.target == target::CARD && self.card.is_slow()
    }
}

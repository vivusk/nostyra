//! What is plugged into the console: a port takes a controller and a memory card, or an
//! adaptor for four controllers (multitap).

use nostyra_core_kit::state_fields;

use crate::card::Card;
use crate::pad::{Kind, Pad};

const PAD_ADDRESS: u8 = 1;
const CARD_ADDRESS: u8 = 0x81;
/// Controllers at an adaptor.
pub const SLOTS: usize = 4;
/// Bytes per controller in an answer about all of them.
const SLOT_SIZE: usize = 8;

/// Who listens.
mod target {
    pub const NOBODY: u8 = 0;
    pub const PAD: u8 = 1;
    pub const CARD: u8 = 2;
    /// Somebody who is not here was addressed.
    pub const LOST: u8 = 3;
    /// The adaptor, about all controllers.
    pub const ALL: u8 = 4;
    /// The adaptor, which was asked for that twice in a row, and stops soon.
    pub const CONFUSED: u8 = 5;
}

pub struct Port {
    /// Without an adaptor only the first one counts.
    pub pads: [Pad; SLOTS],
    /// The card, at an adaptor in the first slot. The others are empty.
    pub card: Card,
    pub has_adaptor: bool,
    target: u8,
    slot: u8,
    /// Bytes exchanged with the adaptor itself.
    step: u8,
    /// The next answer is to be about all controllers.
    wants_all: bool,
    /// The last one was.
    gave_all: bool,
}
state_fields!(Port: pads, card, has_adaptor, target, slot, step, wants_all, gave_all);

impl Port {
    pub fn new() -> Self {
        Self {
            pads: [Kind::default(); SLOTS].map(Pad::new),
            card: Card::new(),
            has_adaptor: false,
            target: target::NOBODY,
            slot: 0,
            step: 0,
            wants_all: false,
            gave_all: false,
        }
    }

    /// Plugs in controllers of a kind, if there are others now.
    pub fn plug(&mut self, kind: Kind, has_adaptor: bool) {
        if self.has_adaptor != has_adaptor || !self.pads.iter().all(|pad| pad.is(kind)) {
            self.pads = [kind; SLOTS].map(Pad::new);
            self.has_adaptor = has_adaptor;
            (self.wants_all, self.gave_all) = (false, false);
        }
    }

    /// How many controllers there can be.
    pub fn places(&self) -> usize {
        if self.has_adaptor {
            SLOTS
        } else {
            1
        }
    }

    /// The console is done with the port.
    pub fn rest(&mut self) {
        self.target = target::NOBODY;
        self.pads.iter_mut().for_each(Pad::rest);
        self.card.rest();
    }

    /// Exchanges a byte. The second value says whether somebody waits for another one.
    pub fn exchange(&mut self, sent: u8) -> (u8, bool) {
        let slot = usize::from(self.slot) % SLOTS;
        let (answer, goes_on) = match self.target {
            target::NOBODY => (0xFF, self.address(sent)),
            target::PAD => {
                if self.step == 1 && slot == 0 {
                    self.wants_all = self.has_adaptor && sent == 1;
                }
                self.step = self.step.saturating_add(1);
                self.pads[slot].exchange(sent)
            }
            target::CARD => self.card.exchange(sent),
            target::ALL | target::CONFUSED => self.exchange_with_adaptor(sent),
            _ => (0xFF, false),
        };
        if !goes_on {
            self.target = target::LOST;
        }
        (answer, goes_on)
    }

    /// Finds out who is meant.
    fn address(&mut self, sent: u8) -> bool {
        let last = if self.has_adaptor { 3 } else { 0 };
        self.step = 0;
        self.slot = 0;
        self.target = match sent {
            PAD_ADDRESS.. if sent - PAD_ADDRESS <= last => {
                self.slot = sent - PAD_ADDRESS;
                let has_pad = self.pads[usize::from(self.slot)].start();
                let gave_all = std::mem::take(&mut self.gave_all);
                if !has_pad {
                    return false;
                }
                if self.slot == 0 && std::mem::take(&mut self.wants_all) {
                    self.gave_all = !gave_all;
                    if gave_all {
                        target::CONFUSED
                    } else {
                        target::ALL
                    }
                } else {
                    target::PAD
                }
            }
            CARD_ADDRESS => {
                self.card.start();
                target::CARD
            }
            _ => return false,
        };
        true
    }

    fn exchange_with_adaptor(&mut self, sent: u8) -> (u8, bool) {
        let step = usize::from(self.step);
        self.step = self.step.saturating_add(1);
        match step {
            0 => (0x80, sent == 0x42),
            1 => {
                self.wants_all = sent == 1;
                (0x5A, true)
            }
            2 if self.target == target::CONFUSED => (self.pads[0].id(), false),
            _ => {
                let (slot, at) = ((step - 2) / SLOT_SIZE, (step - 2) % SLOT_SIZE);
                let Some(pad) = self.pads.get_mut(slot) else {
                    return (0xFF, false);
                };
                let is_there = if at == 0 {
                    pad.start()
                } else {
                    pad.is_connected
                };
                // Each controller gets a command of its own; most programs leave it out.
                let sent = if at == 0 && !(0x42..0x50).contains(&sent) {
                    0x42
                } else {
                    sent
                };
                let answer = if is_there { pad.exchange(sent).0 } else { 0xFF };
                (answer, step + 1 < 2 + SLOTS * SLOT_SIZE)
            }
        }
    }

    /// Whether the next answer takes longer than others.
    pub fn is_slow(&self) -> bool {
        self.target == target::CARD && self.card.is_slow()
    }

    pub fn repair(&mut self) {
        self.target = self.target.min(target::CONFUSED);
    }
}

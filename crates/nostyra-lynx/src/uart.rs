//! Mikey's serial port with nothing plugged in. The transmitter and the receiver share one
//! wire, so whatever is sent comes back; games check that.

use nostyra_core_kit::state_fields;

/// Bits of SERCTL as written.
const TRANSMIT_IRQ: u8 = 0x80;
const RECEIVE_IRQ: u8 = 0x40;
const PARITY: u8 = 0x10;
const RESET_ERRORS: u8 = 0x08;
const BREAK: u8 = 0x02;
const EVEN: u8 = 0x01;
/// And as read.
const TRANSMIT_READY: u8 = 0x80;
const RECEIVE_READY: u8 = 0x40;
const TRANSMIT_EMPTY: u8 = 0x20;
const PARITY_ERROR: u8 = 0x10;
const OVERRUN: u8 = 0x08;
const BREAK_RECEIVED: u8 = 0x02;
const NINTH_BIT: u8 = 0x01;

/// Baud clocks (borrows of timer 4) for a bit and for a character with its 11 bits.
const BIT: i64 = 8;
const CHARACTER: i64 = 11 * BIT;
/// From writing a character to its start on an idle line.
const LEAD: i64 = 2 * BIT;
/// It takes almost 20 microseconds until the end of a character shows in the status.
const LAG_TICKS: i64 = 300;
/// It takes this for a break.
const LONG_BREAK: i64 = 24 * BIT;

#[derive(Default)]
pub struct Uart {
    control: u8,
    holding: u8,
    holding_full: bool,
    /// Until the character in `holding` starts if none is on the wire; 0 if there is none.
    lead: i64,
    /// The character on the wire, its ninth bit, and baud clocks until it is through; 0 if
    /// there is none.
    sending: u8,
    sending_ninth: bool,
    left: i64,
    /// The one before that until the receiver reports it, in the same way.
    arriving: u8,
    arriving_ninth: bool,
    lag: i64,
    /// Received characters that were not read yet, the oldest first, with their ninth bits.
    received: [u8; 2],
    ninth: [bool; 2],
    waiting: u8,
    errors: u8,
    /// Until the wire has been held low for a long break; 0 if it is not or has been.
    break_left: i64,
}

state_fields!(Uart: control, holding, holding_full, lead, sending, sending_ninth, left, arriving, arriving_ninth, lag, received, ninth, waiting, errors, break_left);

impl Uart {
    /// Baud clocks until something happens by itself.
    pub fn next(&self) -> Option<i64> {
        [self.lead, self.left, self.lag, self.break_left]
            .into_iter()
            .filter(|&left| left > 0)
            .min()
    }

    fn breaks(&self) -> bool {
        self.control & BREAK != 0
    }

    /// Goes on by `clocks` baud clocks that lie `period` ticks apart.
    pub fn pass(&mut self, mut clocks: i64, period: i64) {
        /// Counts down and tells whether that was the end.
        fn ends(left: &mut i64, step: i64) -> bool {
            let ends = *left > 0 && *left <= step;
            *left = (*left - step).max(0);
            ends
        }

        while let Some(step) = self.next().filter(|_| clocks > 0) {
            let step = step.min(clocks);
            clocks -= step;
            if ends(&mut self.break_left, step) {
                self.errors |= BREAK_RECEIVED;
            }
            if ends(&mut self.lag, step) {
                self.receive();
            }
            if ends(&mut self.left, step) {
                (self.arriving, self.arriving_ninth) = if self.breaks() {
                    (0, false)
                } else {
                    (self.sending, self.sending_ninth)
                };
                self.lag = (LAG_TICKS - 1) / period.max(16);
                if self.lag == 0 {
                    self.receive();
                }
                if self.holding_full {
                    self.send();
                }
            } else if ends(&mut self.lead, step) {
                self.send();
            }
        }
    }

    fn send(&mut self) {
        self.holding_full = false;
        self.sending = self.holding;
        self.left = CHARACTER;
        let even = self.control & EVEN != 0;
        self.sending_ninth = if self.control & PARITY != 0 {
            // The number of ones, the ninth bit included, is even or odd.
            (self.sending.count_ones() & 1 != 0) == even
        } else {
            even
        };
    }

    fn receive(&mut self) {
        if usize::from(self.waiting) == self.received.len() {
            // The new one takes the place of the last.
            self.errors |= OVERRUN;
            self.waiting -= 1;
        }
        let (character, ninth) = (self.arriving, self.arriving_ninth);
        self.received[usize::from(self.waiting)] = character;
        self.ninth[usize::from(self.waiting)] = ninth;
        self.waiting += 1;
        let odd = (character.count_ones() + u32::from(ninth)) & 1 != 0;
        if self.control & PARITY != 0 && odd == (self.control & EVEN != 0) {
            self.errors |= PARITY_ERROR;
        }
    }

    pub fn status(&self) -> u8 {
        let flag = |set: bool, bit: u8| if set { bit } else { 0 };
        flag(!self.holding_full, TRANSMIT_READY)
            | flag(self.waiting > 0, RECEIVE_READY)
            | flag(
                !self.holding_full && self.left == 0 && self.lag == 0,
                TRANSMIT_EMPTY,
            )
            | self.errors
            | flag(self.ninth[0], NINTH_BIT)
    }

    pub fn set_control(&mut self, value: u8) {
        if value & BREAK != 0 && !self.breaks() {
            self.break_left = LONG_BREAK;
        }
        self.control = value;
        if value & RESET_ERRORS != 0 {
            self.errors = 0;
        }
        if value & BREAK == 0 {
            self.break_left = 0;
        }
    }

    pub fn write(&mut self, value: u8) {
        if !self.holding_full && self.left == 0 {
            self.lead = LEAD;
        }
        self.holding = value;
        self.holding_full = true;
    }

    pub fn read(&mut self) -> u8 {
        let character = self.received[0];
        if self.waiting > 0 {
            self.waiting -= 1;
            if self.waiting > 0 {
                self.received[0] = self.received[1];
                self.ninth[0] = self.ninth[1];
            }
        }
        character
    }

    /// The interrupt is requested as long as this is so.
    pub fn interrupt(&self) -> bool {
        self.control & TRANSMIT_IRQ != 0 && !self.holding_full
            || self.control & RECEIVE_IRQ != 0 && self.waiting > 0
    }

    pub fn repair(&mut self) {
        self.waiting = self.waiting.min(self.received.len() as u8);
        self.lead = self.lead.clamp(0, LEAD);
        self.left = self.left.clamp(0, CHARACTER);
        self.lag = self.lag.clamp(0, LAG_TICKS);
        self.break_left = self.break_left.clamp(0, LONG_BREAK);
    }
}

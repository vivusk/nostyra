//! What is plugged into the 7800, and the switches on it: joysticks with two buttons each.

mod button {
    pub const FIRE_1: u16 = 1 << 0;
    pub const SELECT: u16 = 1 << 2;
    pub const PAUSE: u16 = 1 << 3;
    pub const UP: u16 = 1 << 4;
    pub const DOWN: u16 = 1 << 5;
    pub const LEFT: u16 = 1 << 6;
    pub const RIGHT: u16 = 1 << 7;
    pub const FIRE_2: u16 = 1 << 8;
    pub const RESET: u16 = 1 << 9;
    pub const LEFT_A: u16 = 1 << 10;
    pub const RIGHT_A: u16 = 1 << 11;
}

/// Port B pins that keep a stick in the mode with only one button, as on the 2600.
const ONE_BUTTON: [u8; 2] = [0x04, 0x10];

#[derive(Clone, Copy, Default)]
pub struct Controls {
    pub pads: [u16; 4],
    /// Output and direction of both ports.
    pub outputs: [u8; 2],
    pub directions: [u8; 2],
}

impl Controls {
    fn has_two_buttons(&self, stick: usize) -> bool {
        let pin = ONE_BUTTON[stick];
        self.directions[1] & pin != 0 && self.outputs[1] & pin == 0
    }

    /// INPT0-5.
    pub fn input(&self, index: u16) -> u8 {
        let held = |stick: usize, buttons: u16| self.pads[stick] & buttons != 0;
        let high = match index {
            // With two buttons each has a pin of its own, which goes high.
            0..=3 => {
                let stick = usize::from(index / 2);
                let button = [button::FIRE_2, button::FIRE_1][usize::from(index & 1)];
                self.has_two_buttons(stick) && held(stick, button)
            }
            _ => {
                let stick = usize::from(index & 1);
                self.has_two_buttons(stick) || !held(stick, button::FIRE_1 | button::FIRE_2)
            }
        };
        u8::from(high) << 7
    }

    /// SWCHA, SWACNT, SWCHB, SWBCNT.
    pub fn port(&self, address: u16) -> u8 {
        let port = usize::from(address >> 1 & 1);
        if address & 1 != 0 {
            return self.directions[port];
        }
        let pins = if port == 0 {
            self.sticks()
        } else {
            self.panel()
        };
        pins & !self.directions[port] | self.outputs[port] & self.directions[port]
    }

    pub fn write_port(&mut self, address: u16, value: u8) {
        let port = usize::from(address >> 1 & 1);
        if address & 1 != 0 {
            self.directions[port] = value;
        } else {
            self.outputs[port] = value;
        }
    }

    /// Low means pressed: up, down, left, right from bit 4 on, the second player below.
    fn sticks(&self) -> u8 {
        let stick = |pad: u16| {
            [button::UP, button::DOWN, button::LEFT, button::RIGHT]
                .into_iter()
                .enumerate()
                .fold(0, |held, (bit, id)| held | u8::from(pad & id != 0) << bit)
        };
        !(stick(self.pads[0]) << 4 | stick(self.pads[1]))
    }

    /// The switches, low while they are held. Those for the difficulty are at A then.
    fn panel(&self) -> u8 {
        let pad = self.pads[0];
        let held = |button: u16, bit: u8| u8::from(pad & button != 0) << bit;
        !(held(button::RESET, 0)
            | held(button::SELECT, 1)
            | held(button::PAUSE, 3)
            | held(button::LEFT_A, 6)
            | held(button::RIGHT_A, 7))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_choose_between_one_button_and_two() {
        let mut controls = Controls {
            pads: [button::FIRE_1, button::FIRE_2, 0, 0],
            ..Controls::default()
        };
        let inputs = |controls: &Controls| [0, 1, 2, 3, 4, 5].map(|i| controls.input(i) >> 7);
        // Both buttons are the one of the 2600's joystick, low while it is held.
        assert_eq!(inputs(&controls), [0, 0, 0, 0, 0, 0]);
        controls.write_port(3, 0x14);
        controls.write_port(2, 0);
        // The right button is on the lower pin.
        assert_eq!(inputs(&controls), [0, 1, 1, 0, 1, 1]);
        controls.write_port(2, 0x10);
        assert_eq!(inputs(&controls), [0, 1, 0, 0, 1, 0]);
    }

    #[test]
    fn switches_are_low_while_held() {
        let mut controls = Controls::default();
        assert_eq!(controls.port(2), 0xFF);
        controls.pads[0] = button::RESET | button::SELECT | button::PAUSE;
        assert_eq!(controls.port(2), 0xF4);
        controls.pads = [button::UP, button::RIGHT, 0, 0];
        assert_eq!(controls.port(0), 0xE7);
    }
}

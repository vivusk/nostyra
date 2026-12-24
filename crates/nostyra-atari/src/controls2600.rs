//! What is plugged into the 2600, and the switches on it.
//!
//! Joysticks and paddles use the same sockets but other pins. A game that has asked for the
//! paddles' position of late, and not for a joystick's button, is played with paddles; the
//! D-pad turns them.

/// Buttons as libretro numbers them.
mod button {
    pub const FIRE: u16 = 1 << 0;
    pub const SELECT: u16 = 1 << 2;
    pub const RESET: u16 = 1 << 3;
    pub const UP: u16 = 1 << 4;
    pub const DOWN: u16 = 1 << 5;
    pub const LEFT: u16 = 1 << 6;
    pub const RIGHT: u16 = 1 << 7;
    pub const LEFT_A: u16 = 1 << 10;
    pub const RIGHT_A: u16 = 1 << 11;
    pub const LEFT_B: u16 = 1 << 12;
    pub const RIGHT_B: u16 = 1 << 13;
    pub const COLOR: u16 = 1 << 14;
    pub const GRAY: u16 = 1 << 15;
}

const SWITCH_COLOR: u8 = 0x08;
const SWITCH_LEFT: u8 = 0x40;
const SWITCH_RIGHT: u8 = 0x80;

/// How far a paddle turns, and by how much in a frame.
const TURN: i32 = 1000;
const SLOW: i32 = 8;
const FAST: i32 = 28;
const SPEED_UP: u8 = 12;
/// Frames for which it counts that a game asked for something.
const OF_LATE: u8 = 60;
const NEVER: u8 = u8::MAX;
/// Clocks until a paddle's capacitor is full, at both ends of the turn.
const SHORTEST: i32 = 200;
const LONGEST: i32 = 28_000;

#[derive(Clone, Copy)]
pub struct Controls {
    pub pads: [u16; 4],
    /// The console's switches that stay where they are put, as the port shows them.
    pub switches: u8,
    /// 0 is all the way to the right, where the capacitor fills fastest.
    pub paddles: [u16; 4],
    /// Frames each paddle has been turning in one direction.
    pub turning: [u8; 4],
    /// Frames since the game asked for a paddle, and for a joystick's button.
    pub since_paddle: u8,
    pub since_fire: u8,
    /// Clock since which the capacitors fill, or that they are being emptied.
    pub filling_since: i32,
    pub emptying: bool,
    /// Buttons stay pressed until the program lets go of them.
    pub latching: bool,
    pub latched: [bool; 2],
    /// Output and direction of both ports.
    pub outputs: [u8; 2],
    pub directions: [u8; 2],
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            pads: [0; 4],
            switches: SWITCH_COLOR,
            paddles: [TURN as u16 / 2; 4],
            turning: [0; 4],
            since_paddle: NEVER,
            since_fire: NEVER,
            filling_since: 0,
            emptying: false,
            latching: false,
            latched: [false; 2],
            outputs: [0; 2],
            directions: [0; 2],
        }
    }
}

impl Controls {
    fn has_paddles(&self) -> bool {
        self.since_paddle < OF_LATE && self.since_fire >= OF_LATE
    }

    /// Another program may begin.
    pub fn forget(&mut self) {
        (self.since_paddle, self.since_fire) = (NEVER, NEVER);
    }

    pub fn begin_frame(&mut self) {
        for since in [&mut self.since_paddle, &mut self.since_fire] {
            *since = since.saturating_add(1);
        }
        let pad = self.pads[0];
        for (pressed, switch, on) in [
            (button::LEFT_A, SWITCH_LEFT, true),
            (button::LEFT_B, SWITCH_LEFT, false),
            (button::RIGHT_A, SWITCH_RIGHT, true),
            (button::RIGHT_B, SWITCH_RIGHT, false),
            (button::COLOR, SWITCH_COLOR, true),
            (button::GRAY, SWITCH_COLOR, false),
        ] {
            if pad & pressed != 0 {
                self.switches = self.switches & !switch | if on { switch } else { 0 };
            }
        }
        for i in 0..4 {
            let pad = self.pads[i];
            let direction = i32::from(pad & (button::LEFT | button::DOWN) != 0)
                - i32::from(pad & (button::RIGHT | button::UP) != 0);
            if direction == 0 {
                self.turning[i] = 0;
                continue;
            }
            let time = i32::from(self.turning[i]);
            let speed = SLOW + (FAST - SLOW) * time / i32::from(SPEED_UP);
            self.turning[i] = (self.turning[i] + 1).min(SPEED_UP);
            self.paddles[i] =
                (i32::from(self.paddles[i]) + direction * speed).clamp(0, TURN) as u16;
        }
        if self.latching {
            for (latched, pad) in self.latched.iter_mut().zip(self.pads) {
                *latched |= pad & button::FIRE != 0;
            }
        }
    }

    pub fn finish_frame(&mut self, clocks: i32) {
        self.filling_since = (self.filling_since - clocks).max(-LONGEST);
    }

    /// The program wrote VBLANK, whose upper bits are about the inputs.
    pub fn blank(&mut self, value: u8, clock: i32) {
        let empties = value & 0x80 != 0;
        if self.emptying && !empties {
            self.filling_since = clock;
        }
        self.emptying = empties;
        self.latching = value & 0x40 != 0;
        if !self.latching {
            self.latched = [false; 2];
        }
    }

    /// INPT0-5.
    pub fn input(&mut self, index: u16, clock: i32) -> u8 {
        let index = usize::from(index);
        let high = if index < 4 {
            self.since_paddle = 0;
            let turned = i32::from(self.paddles[index]);
            let time = SHORTEST + (LONGEST - SHORTEST) / TURN * turned;
            // Without a paddle the pin stays low.
            self.has_paddles() && !self.emptying && clock - self.filling_since >= time
        } else {
            self.since_fire = 0;
            let fire = self.pads[index - 4] & button::FIRE != 0;
            if self.latching {
                self.latched[index - 4] |= fire;
                !self.latched[index - 4]
            } else {
                !fire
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
        // Pins that the program drives show what it wrote. The sticks can still pull them down.
        let (output, driven) = (self.outputs[port], self.directions[port]);
        if port == 0 {
            self.sticks() & (output | !driven)
        } else {
            self.panel() & !driven | output & driven
        }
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
        if self.has_paddles() {
            let fire = |i: usize, bit: u8| u8::from(self.pads[i] & button::FIRE != 0) << bit;
            return !(fire(0, 7) | fire(1, 6) | fire(2, 3) | fire(3, 2));
        }
        let stick = |pad: u16| {
            [button::UP, button::DOWN, button::LEFT, button::RIGHT]
                .into_iter()
                .enumerate()
                .fold(0, |held, (bit, id)| held | u8::from(pad & id != 0) << bit)
        };
        !(stick(self.pads[0]) << 4 | stick(self.pads[1]))
    }

    fn panel(&self) -> u8 {
        let pad = self.pads[0];
        let released =
            u8::from(pad & button::RESET == 0) | u8::from(pad & button::SELECT == 0) << 1;
        // Bits 2, 4 and 5 lead nowhere.
        released | self.switches | 0x34
    }

    pub fn repair(&mut self) {
        for paddle in &mut self.paddles {
            *paddle = (*paddle).min(TURN as u16);
        }
        for turning in &mut self.turning {
            *turning = (*turning).min(SPEED_UP);
        }
        // The last instruction of a frame may have begun it in the next one.
        self.filling_since = self.filling_since.clamp(-LONGEST, 1000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the D-pad turns a paddle after frames in which the game asks for these pins.
    fn turns(controls: &mut Controls, frames: usize, pins: &[u16]) -> bool {
        for _ in 0..frames {
            controls.begin_frame();
            for &pin in pins {
                controls.input(pin, 0);
            }
        }
        controls.has_paddles()
    }

    #[test]
    fn what_a_game_asks_for_of_late_decides_what_is_plugged_in() {
        let mut controls = Controls::default();
        assert!(!turns(&mut controls, 10, &[]));
        assert!(turns(&mut controls, 1, &[0]));
        // Joysticks' buttons, and paddles only by the way.
        assert!(!turns(&mut controls, 100, &[0, 4]));
        // One look at a button, on the title screen say, is not for good.
        assert!(!turns(&mut controls, 1, &[0, 4]));
        assert!(turns(&mut controls, 60, &[0]));
        // Neither are the paddles.
        assert!(!turns(&mut controls, 60, &[]));
        turns(&mut controls, 1, &[0, 4]);
        controls.forget();
        assert!(turns(&mut controls, 1, &[0]));
    }
}

//! Controllers: the digital one, and the one with sticks and motors (DualShock), which
//! listens to commands of its own.

use nostyra_core_kit::state_fields;

const POLL: u8 = 0x42;
const CONFIGURE: u8 = 0x43;
const SET_MODE: u8 = 0x44;
const MAP_MOTORS: u8 = 0x4D;

/// What the user plugs in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// With sticks, once the game asks for them.
    #[default]
    DualShock,
    /// The same, with its analog button pressed already.
    Analog,
    Digital,
}

/// Bits of the buttons under the sticks.
const STICK_BUTTONS: u16 = 6;
/// What a byte of a poll is for, after [`MAP_MOTORS`].
const SMALL_MOTOR: u8 = 0;
const LARGE_MOTOR: u8 = 1;
const NO_MOTOR: u8 = 0xFF;

pub struct Pad {
    /// One bit per button, 0 while it is pressed.
    pub buttons: u16,
    /// Right stick right and down, then the left one. 0x80 is the middle.
    pub sticks: [u8; 4],
    pub is_connected: bool,
    has_sticks: bool,
    /// The sticks count.
    is_analog: bool,
    is_configuring: bool,
    /// It was, once. The old way to move the motor is gone since then.
    was_configured: bool,
    motor_map: [u8; 6],
    /// The byte before, for the old way.
    motor_byte: u8,
    /// How fast the large motor turns, and whether the small one does.
    pub large_motor: u8,
    pub small_motor: bool,
    step: u8,
    command: u8,
    reply: [u8; 6],
    length: u8,
}
state_fields!(Pad:
    buttons, sticks, is_connected, has_sticks, is_analog, is_configuring, was_configured,
    motor_map, motor_byte, large_motor, small_motor, step, command, reply, length,
);

impl Pad {
    pub fn new(kind: Kind) -> Self {
        Self {
            buttons: 0xFFFF,
            sticks: [0x80; 4],
            is_connected: true,
            has_sticks: kind != Kind::Digital,
            is_analog: kind == Kind::Analog,
            is_configuring: false,
            was_configured: false,
            motor_map: [NO_MOTOR; 6],
            motor_byte: 0,
            large_motor: 0,
            small_motor: false,
            step: 0,
            command: 0,
            reply: [0; 6],
            length: 0,
        }
    }

    pub fn is(&self, kind: Kind) -> bool {
        self.has_sticks == (kind != Kind::Digital)
    }

    /// The sticks count. Without them programs see the buttons alone.
    pub fn uses_sticks(&self) -> bool {
        self.is_analog
    }

    /// The user pressed the analog button, until its light was on or off.
    pub fn switch_sticks(&mut self, on: bool) {
        self.is_analog = on && self.has_sticks;
    }

    pub fn rest(&mut self) {
        self.step = 0;
    }

    /// The controller was addressed. False if there is none.
    pub fn start(&mut self) -> bool {
        self.step = 1;
        self.is_connected
    }

    /// The first byte of its answers.
    pub fn id(&self) -> u8 {
        if self.is_configuring {
            0xF3
        } else if self.is_analog {
            0x73
        } else {
            0x41
        }
    }

    /// Exchanges a byte. The second value says whether the controller goes on.
    pub fn exchange(&mut self, sent: u8) -> (u8, bool) {
        let step = self.step;
        self.step = step.saturating_add(1);
        match step {
            1 => (self.id(), self.begin(sent)),
            2 => (0x5A, true),
            3.. if step - 3 < self.length => {
                let at = usize::from(step - 3);
                let answer = self.reply[at % 6];
                self.take(at, sent);
                (answer, step - 2 < self.length)
            }
            _ => (0xFF, false),
        }
    }

    /// Prepares the answer to a command.
    fn begin(&mut self, command: u8) -> bool {
        self.command = command;
        self.length = if self.is_analog || self.is_configuring {
            6
        } else {
            2
        };
        let [low, high] = if self.is_analog || self.is_configuring {
            self.buttons
        } else {
            self.buttons | STICK_BUTTONS
        }
        .to_le_bytes();
        let [a, b, c, d] = self.sticks;
        let inputs = [low, high, a, b, c, d];
        self.reply = match command {
            POLL => inputs,
            CONFIGURE if self.has_sticks && !self.is_configuring => inputs,
            0x40..=0x4F if self.is_configuring => match command {
                0x45 => [1, 2, u8::from(self.is_analog), 2, 1, 0],
                0x47 => [0, 0, 2, 0, 1, 0],
                MAP_MOTORS => self.motor_map,
                _ => [0; 6],
            },
            _ => return false,
        };
        true
    }

    /// The command's byte number `at`.
    fn take(&mut self, at: usize, value: u8) {
        match (self.command, at) {
            (POLL, _) => self.move_motors(at, value),
            (CONFIGURE, 0) if value <= 1 => {
                self.is_configuring = value == 1;
                self.was_configured = true;
            }
            (SET_MODE, 0) if value <= 1 => self.is_analog = value == 1,
            (0x46, 0) => {
                let answer = match value {
                    0 => [1, 2, 0, 10],
                    1 => [1, 1, 1, 20],
                    _ => [0; 4],
                };
                self.reply[2..].copy_from_slice(&answer);
            }
            (0x48, 0) => self.reply[4] = u8::from(value <= 1),
            (0x4C, 0) => {
                self.reply[3] = match value {
                    0 => 4,
                    1 => 7,
                    _ => 0,
                }
            }
            (MAP_MOTORS, _) => {
                self.motor_map[at % 6] = value;
                self.large_motor = 0;
                self.small_motor = false;
            }
            _ => {}
        }
    }

    fn move_motors(&mut self, at: usize, value: u8) {
        if !self.has_sticks {
            return;
        }
        if self.was_configured {
            match self.motor_map[at % 6] {
                SMALL_MOTOR => self.small_motor = value & 1 != 0,
                LARGE_MOTOR => self.large_motor = value,
                _ => {}
            }
        } else if at == 0 {
            self.motor_byte = value;
        } else if at == 1 {
            self.small_motor = self.motor_byte & 0xC0 == 0x40 && value & 1 != 0;
        }
    }
}

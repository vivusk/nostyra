//! How somebody with an ordinary controller holds a Wii Remote: which button is which, where
//! the remote points, and how it is turned and shaken.

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, TAU};

use nostyra_core_kit::Input;

use super::radio::remote::{button, Held, Nunchuk};
use super::radio::REMOTES;

/// What the player holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grip {
    /// The remote in one hand, a Nunchuk in the other.
    #[default]
    Nunchuk,
    /// Only the remote, pointing at the television.
    Alone,
    /// The remote in both hands, with the pad on the left.
    Sideways,
    /// Nothing: the player uses a controller of the GameCube.
    Nothing,
}

impl Grip {
    /// The option's text, and what it means.
    pub const NAMES: [(&'static str, Self); 4] = [
        ("Wii Remote and Nunchuk", Self::Nunchuk),
        ("Wii Remote", Self::Alone),
        ("Wii Remote sideways", Self::Sideways),
        ("GameCube controller", Self::Nothing),
    ];

    pub fn of(name: &str) -> Self {
        let found = Self::NAMES.iter().find(|(known, _)| *known == name);
        found.map_or(Self::default(), |(_, grip)| *grip)
    }
}

/// The controller's bits, as in [`Input::pads`]. L2 and R2 shake, see [`Hand::hold`].
mod pad {
    pub const B: usize = 0;
    pub const Y: usize = 1;
    pub const SELECT: usize = 2;
    pub const START: usize = 3;
    pub const UP: usize = 4;
    pub const DOWN: usize = 5;
    pub const LEFT: usize = 6;
    pub const RIGHT: usize = 7;
    pub const A: usize = 8;
    pub const X: usize = 9;
    pub const L: usize = 10;
    pub const R: usize = 11;
    pub const L2: usize = 12;
    pub const R2: usize = 13;
    pub const L3: usize = 14;
    pub const R3: usize = 15;
}

/// Where Dolphin has them, too: the names in the app's settings are those of both. X and Y are
/// the Nunchuk's.
const UPRIGHT: &[(usize, u16)] = &[
    (pad::A, button::A),
    (pad::B, button::B),
    (pad::START, button::ONE),
    (pad::SELECT, button::TWO),
    (pad::L, button::MINUS),
    (pad::R, button::PLUS),
    (pad::R3, button::HOME),
    (pad::UP, button::UP),
    (pad::DOWN, button::DOWN),
    (pad::LEFT, button::LEFT),
    (pad::RIGHT, button::RIGHT),
];

/// The remote's front points to the left: what was up is left now.
const TURNED: &[(usize, u16)] = &[
    (pad::A, button::TWO),
    (pad::B, button::ONE),
    (pad::X, button::A),
    (pad::Y, button::B),
    (pad::START, button::PLUS),
    (pad::SELECT, button::MINUS),
    (pad::L, button::MINUS),
    (pad::R, button::PLUS),
    (pad::R3, button::HOME),
    (pad::LEFT, button::UP),
    (pad::RIGHT, button::DOWN),
    (pad::UP, button::RIGHT),
    (pad::DOWN, button::LEFT),
];
/// Left, right, up, down of a stick that takes the place of the pad.
const STICK_AS_PAD: [u16; 4] = [button::UP, button::DOWN, button::RIGHT, button::LEFT];

/// From where a stick counts, and from where it counts as a pressed pad.
const REST: f32 = 0.15;
const PRESSED: f32 = 0.5;
/// How far the pointer goes in a field with the stick at its end; the picture is two wide.
const POINTER_STEP: f32 = 0.045;
/// Fields for one shake to and fro, and how strong it is, in g.
pub const SHAKE_FIELDS: u8 = 10;
const SHAKE: f32 = 3.0;

/// A stick's way, from -1 to 1, without its rest.
fn way(by: i16) -> f32 {
    let by = (f32::from(by) / 32767.0).max(-1.0);
    let far = (by.abs() - REST).max(0.0) / (1.0 - REST);
    far.copysign(by)
}

/// What one player does, and what of it lasts from field to field.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hand {
    /// Whether the player has pointed at the television yet: a hand that never did would be in
    /// the way of the others.
    pub points: bool,
    pub pointer: [f32; 2],
    /// Fields since the shaking began, up to one to and fro: the Nunchuk, the remote.
    pub shaken: [u8; 2],
    /// Where the mouse was. Not in a state: it is on the player's table.
    pub mouse: [i16; 2],
}

impl Hand {
    /// The first player points at the middle of the television.
    pub fn new(number: usize) -> Self {
        Self {
            points: number == 0,
            ..Self::default()
        }
    }

    /// One field with these controls. A finger or the mouse on the picture belongs to the first
    /// player. Whatever moved last says where the remote points: stick, mouse or finger.
    pub fn hold(&mut self, number: usize, input: &Input, grip: Grip) -> Held {
        let pressed = |button: usize| input.pads[number] >> button & 1 != 0;
        let [x, y, right_x, right_y] = input.sticks[number].map(way);
        let sideways = grip == Grip::Sideways;
        let list = if sideways { TURNED } else { UPRIGHT };
        let list = list.iter().filter(|(button, _)| pressed(*button));
        let mut buttons = list.fold(0, |buttons, (_, bit)| buttons | bit);
        if sideways {
            let sides = [-x, x, -y, y].into_iter().zip(STICK_AS_PAD);
            let far = sides.filter(|(far, _)| *far > PRESSED);
            buttons |= far.fold(0, |buttons, (_, bit)| buttons | bit);
        } else {
            let mouse = std::mem::replace(&mut self.mouse, input.mouse);
            let moved = Some(input.mouse).filter(|at| *at != mouse);
            self.point(
                [right_x, right_y],
                pressed(pad::L3),
                input.pointer.or(moved).filter(|_| number == 0),
            );
        }
        let [other, shake] = [pad::L2, pad::R2].map(pressed);
        // Without a Nunchuk either button is as good.
        let shake = shake || other && grip != Grip::Nunchuk;
        let [other, shake] = self.shake([other, shake]);
        let mut acceleration = if sideways {
            // Between flat and upright, as people hold it. Turned like a wheel, to the right
            // with the front up.
            let (sin, cos) = (right_x * FRAC_PI_2).sin_cos();
            [-cos * FRAC_1_SQRT_2, -sin, cos * FRAC_1_SQRT_2]
        } else {
            Held::default().acceleration
        };
        // Up and down, which is what New Super Mario Bros. Wii looks for, and upright to the
        // sides too.
        if sideways {
            acceleration[0] -= shake * FRAC_1_SQRT_2;
            acceleration[2] += shake * FRAC_1_SQRT_2;
        } else {
            acceleration[0] += shake;
            acceleration[2] += shake;
        }
        let nunchuk = (grip == Grip::Nunchuk).then(|| Nunchuk {
            c: pressed(pad::X),
            z: pressed(pad::Y),
            stick: [x, -y],
            acceleration: [other, 0.0, 1.0 + other],
        });
        Held {
            buttons,
            pointer: (self.points && !sideways).then_some(self.pointer),
            acceleration,
            nunchuk,
        }
    }

    fn point(&mut self, by: [f32; 2], to_middle: bool, finger: Option<[i16; 2]>) {
        self.points |= by != [0.0; 2] || to_middle || finger.is_some();
        for (at, by) in self.pointer.iter_mut().zip(by) {
            // Small ways are for small steps.
            *at = (*at + by * by.abs() * POINTER_STEP).clamp(-1.0, 1.0);
        }
        if to_middle {
            self.pointer = [0.0; 2];
        }
        if let Some(finger) = finger {
            self.pointer = finger.map(|by| (f32::from(by) / 32767.0).clamp(-1.0, 1.0));
        }
    }

    /// To and fro as long as the button is held, and once at least.
    fn shake(&mut self, pressed: [bool; 2]) -> [f32; 2] {
        std::array::from_fn(|half| {
            let shaken = &mut self.shaken[half];
            if *shaken == 0 && !pressed[half] {
                return 0.0;
            }
            let part = f32::from(*shaken) / f32::from(SHAKE_FIELDS);
            *shaken = (*shaken + 1) % SHAKE_FIELDS;
            ((part + 0.05) * TAU).sin() * SHAKE
        })
    }
}

pub fn hands() -> [Hand; REMOTES] {
    std::array::from_fn(Hand::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(pads: u16, sticks: [i16; 4]) -> Input {
        let mut input = Input::NONE;
        (input.pads[0], input.sticks[0]) = (pads, sticks);
        input
    }

    #[test]
    fn a_pad_is_a_remote_with_a_nunchuk() {
        let mut hand = Hand::new(0);
        let buttons = 1 << pad::A | 1 << pad::UP | 1 << pad::X;
        let held = hand.hold(0, &input(buttons, [0x7FFF, 0, 0, 0]), Grip::Nunchuk);
        assert_eq!(held.buttons, button::A | button::UP);
        assert_eq!(held.pointer, Some([0.0; 2]));
        let nunchuk = held.nunchuk.expect("a Nunchuk");
        assert!(nunchuk.c && !nunchuk.z && nunchuk.stick == [1.0, 0.0]);
        let held = hand.hold(0, &input(0, [0; 4]), Grip::Alone);
        assert_eq!((held.nunchuk, held.acceleration), (None, [0.0, 0.0, 1.0]));
    }

    #[test]
    fn sideways_the_pad_is_turned() {
        let mut hand = Hand::new(0);
        let held = hand.hold(0, &input(1 << pad::LEFT, [0; 4]), Grip::Sideways);
        assert_eq!((held.buttons, held.pointer), (button::UP, None));
        let held = hand.hold(0, &input(0, [0x7FFF, 0, 0x7FFF, 0]), Grip::Sideways);
        assert_eq!(held.buttons, button::DOWN);
        // Turned right as far as it goes, the front is up.
        assert!(held.acceleration[1] < -0.99 && held.acceleration[2].abs() < 0.01);
    }

    #[test]
    fn the_pointer_moves_and_stays() {
        let mut hand = Hand::new(1);
        assert_eq!(hand.hold(0, &Input::NONE, Grip::Nunchuk).pointer, None);
        for _ in 0..100 {
            hand.hold(0, &input(0, [0, 0, 0x7FFF, -0x8000]), Grip::Nunchuk);
        }
        let still = hand.hold(0, &Input::NONE, Grip::Nunchuk);
        assert_eq!(still.pointer, Some([1.0, -1.0]));
        let mut finger = Input::NONE;
        finger.pointer = Some([-0x7FFF, 0]);
        assert_eq!(
            hand.hold(0, &finger, Grip::Alone).pointer,
            Some([-1.0, 0.0])
        );
        let middle = hand.hold(0, &input(1 << pad::L3, [0; 4]), Grip::Alone);
        assert_eq!(middle.pointer, Some([0.0; 2]));
    }

    #[test]
    fn the_pointer_follows_the_mouse_until_the_stick_moves_it() {
        let mut hand = Hand::new(0);
        let mut mouse = Input::NONE;
        mouse.mouse = [0x7FFF, -0x7FFF];
        let held = hand.hold(0, &mouse, Grip::Nunchuk);
        assert_eq!(held.pointer, Some([1.0, -1.0]));
        mouse.sticks[0] = [0, 0, -0x8000, 0];
        for _ in 0..100 {
            hand.hold(0, &mouse, Grip::Nunchuk);
        }
        mouse.sticks[0] = [0; 4];
        let held = hand.hold(0, &mouse, Grip::Nunchuk);
        assert_eq!(held.pointer, Some([-1.0, -1.0]), "the mouse lies still");
        // It is the first player's.
        let mut other = Hand::new(1);
        assert_eq!(other.hold(1, &mouse, Grip::Nunchuk).pointer, None);
    }

    #[test]
    fn each_hand_shakes_what_it_holds() {
        for (button, moves) in [(pad::L2, [true, false]), (pad::R2, [false, true])] {
            let held = Hand::new(0).hold(0, &input(1 << button, [0; 4]), Grip::Nunchuk);
            let nunchuk = held.nunchuk.expect("a Nunchuk").acceleration;
            assert_eq!([nunchuk[0] != 0.0, held.acceleration[0] != 0.0], moves);
            let held = Hand::new(0).hold(0, &input(1 << button, [0; 4]), Grip::Alone);
            assert!(held.acceleration[0] != 0.0);
        }
    }

    #[test]
    fn a_shake_goes_to_and_fro_and_ends() {
        let mut hand = Hand::new(0);
        let mut ways = vec![hand.hold(0, &input(1 << pad::R2, [0; 4]), Grip::Alone)];
        ways.extend((1..20).map(|_| hand.hold(0, &Input::NONE, Grip::Alone)));
        let ways: Vec<f32> = ways.iter().map(|held| held.acceleration[0]).collect();
        assert!(ways.iter().any(|by| *by > 2.0) && ways.iter().any(|by| *by < -2.0));
        assert_eq!(ways[SHAKE_FIELDS as usize..], [0.0; 10]);
    }
}

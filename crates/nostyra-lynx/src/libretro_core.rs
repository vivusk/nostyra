//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{AvInfo, Content, Input, Machine, Memory, Outputs, Picture, MAX_PORTS};

use crate::bus::CLOCK_RATE;
use crate::cartridge;
use crate::console::{Console, FRAME};
use crate::picture::{Rotation, Screen};
use crate::synth::SAMPLE_RATE;
use crate::video::{HEIGHT, WIDTH};

/// libretro numbers of the buttons at the bits of JOYSTICK, from bit 0: A, B, Option 2 (R),
/// Option 1 (L), then the cross as the game sees it: right, left, down, up.
const BUTTONS: [u16; 4] = [8, 0, 11, 10];
const START: u16 = 3;
const UP: u16 = 4;
const DOWN: u16 = 5;
const LEFT: u16 = 6;
const RIGHT: u16 = 7;

/// Which direction on the pad stands for right, left, down and up in the game. For games
/// that are played upright the cross turns with the picture.
fn cross(rotation: Rotation) -> [u16; 4] {
    match rotation {
        Rotation::None => [RIGHT, LEFT, DOWN, UP],
        Rotation::Left => [DOWN, UP, LEFT, RIGHT],
        Rotation::Right => [UP, DOWN, RIGHT, LEFT],
    }
}

/// JOYSTICK and SWITCHES. The console's cross can only be pushed to one side: opposite
/// directions cancel each other. Games are not made for both at once.
fn console_buttons(pad: u16, rotation: Rotation) -> [u8; 2] {
    let numbers = BUTTONS.into_iter().chain(cross(rotation));
    let joystick = numbers
        .enumerate()
        .fold(0, |bits, (i, number)| bits | (pad >> number & 1) << i);
    let joystick = [0x30, 0xC0].into_iter().fold(joystick as u8, |bits, both| {
        if bits & both == both {
            bits & !both
        } else {
            bits
        }
    });
    [joystick, (pad >> START & 1) as u8]
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_lynx";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"lnx|lyx|o|bll";
    const BUTTONS: c_uint = 12;

    fn load(content: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        let content = cartridge::Content::parse(content.data).ok()?;
        Some(Self::new(content))
    }

    fn av_info(machine: Option<&Self>) -> AvInfo {
        let rotation = machine.map_or(Rotation::None, Self::rotation);
        let (width, height) = Screen::size(rotation);
        AvInfo {
            width,
            height,
            max_width: WIDTH,
            max_height: WIDTH.max(HEIGHT),
            aspect_ratio: width as f32 / height as f32,
            fps: f64::from(CLOCK_RATE) / FRAME as f64,
            sample_rate: SAMPLE_RATE.into(),
        }
    }

    fn ports(_: &[c_uint; MAX_PORTS]) -> usize {
        1
    }

    fn reset(&mut self) {
        Self::reset(self);
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        let [joystick, switches] = console_buttons(input.pads[0], self.rotation());
        self.hold_buttons(joystick, switches);
        self.set_muted(!outputs.audio);
        self.run_frame(outputs.video);
    }

    fn picture(&mut self) -> Picture<'_> {
        let (width, height) = Screen::size(self.rotation());
        Picture {
            pixels: self.pixels(),
            width,
            height,
            stride: width,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        Self::audio(self)
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Battery => self.battery_ram(),
            Memory::Clock => &mut [],
            Memory::Work => self.work_ram(),
        }
    }
}

nostyra_core_kit::export_libretro_core!(Console);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cross_turns_with_the_picture() {
        let press = |number: u16, rotation| console_buttons(1 << number, rotation)[0];
        let all = |rotation| [UP, DOWN, LEFT, RIGHT].map(|number| press(number, rotation));
        assert_eq!(all(Rotation::None), [0x80, 0x40, 0x20, 0x10]);
        assert_eq!(all(Rotation::Left), [0x20, 0x10, 0x40, 0x80]);
        assert_eq!(all(Rotation::Right), [0x10, 0x20, 0x80, 0x40]);
    }

    #[test]
    fn opposite_directions_cancel_each_other() {
        let press = |numbers: &[u16], rotation| {
            console_buttons(numbers.iter().map(|number| 1 << number).sum(), rotation)[0]
        };
        for rotation in [Rotation::None, Rotation::Left, Rotation::Right] {
            let up = press(&[UP], rotation);
            assert_eq!(press(&[LEFT, RIGHT], rotation), 0);
            assert_eq!(press(&[UP, DOWN], rotation), 0);
            assert_eq!(press(&[UP, LEFT, RIGHT], rotation), up);
            assert_eq!(press(&[UP, DOWN, LEFT, RIGHT, 8], rotation), 0x01);
        }
    }

    #[test]
    fn the_other_buttons_are_where_the_app_says() {
        let press = |number: u16| console_buttons(1 << number, Rotation::None);
        assert_eq!(press(8), [0x01, 0]);
        assert_eq!(press(0), [0x02, 0]);
        assert_eq!(press(10), [0x08, 0]);
        assert_eq!(press(11), [0x04, 0]);
        assert_eq!(press(3), [0, 1]);
        assert_eq!(press(2), [0, 0]);
    }
}

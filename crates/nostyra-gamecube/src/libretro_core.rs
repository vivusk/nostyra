//! `Player` as a libretro core.

use std::ffi::{c_uint, CStr};
use std::path::Path;

use nostyra_core_kit::{
    AvInfo, Content, DiscDrive, Input, KeptFile, Machine, Memory, Outputs, Picture, Startup,
    MAX_PORTS,
};

use crate::disc::Disc;
use crate::player::{Player, CARD_FILE};
use crate::sound::RATE;
use crate::wii::{Grip, NO_DEVICE};

const SCALE_OPTION: &CStr = c"nostyra_gamecube_resolution";
const WIDTH_OPTION: &CStr = c"nostyra_gamecube_wii_picture";
const GRIP_OPTION: &CStr = c"nostyra_gamecube_wii_controls";

/// The controller's bits for the libretro buttons: B, Y, Select, Start, up, down, left,
/// right, A, X, L, R. Z is above the right trigger.
const PAD_BITS: [u16; 12] = [0x200, 0x800, 0, 0x1000, 8, 4, 1, 2, 0x100, 0x400, 0, 0x10];
/// The triggers click at the end of their way.
const CLICKS: [u16; 2] = [0x40, 0x20];
const CLICK_FROM: u8 = 0xE0;
/// How far a trigger goes with the button for a light press.
const LIGHT: u8 = 0x70;
/// How far a stick of this console goes to each side. Games expect no more.
const STICK: i32 = 100;

fn stick(right: i16, down: i16) -> [u8; 2] {
    let way = |far: i32| (128 + far * STICK / 0x7FFF).clamp(0, 255) as u8;
    [way(right.into()), way(-i32::from(down))]
}

/// How far a trigger is pressed.
fn trigger(far: i16, button: bool, light: bool) -> u8 {
    match (far, button) {
        // A frontend that only knows buttons.
        (..=0, true) => 0xFF,
        (..=0, false) if light => LIGHT,
        _ => (far >> 7).clamp(0, 0xFF) as u8,
    }
}

impl Machine for Player {
    const NAME: &'static CStr = c"nostyra_gamecube";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"iso|gcm|rvz|ciso|gcz|m3u|dol";
    const BUTTONS: c_uint = 16;

    const LOADS_BY_PATH: bool = true;
    const HAS_STICKS: bool = true;
    const HAS_TRIGGERS: bool = true;
    /// Where a Wii Remote points.
    const HAS_POINTER: bool = true;
    const HAS_RUMBLE: bool = true;
    const HAS_DISCS: bool = true;
    const CHANGES_FRAME_RATE: bool = true;
    /// With the pictures that the graphics chip has.
    const STATE_SIZE_CHANGES: bool = true;
    const OPTIONS: &'static [(&'static CStr, &'static CStr)] =
        &[
            (SCALE_OPTION, c"Resolution; 1x|2x|3x|4x"),
            (WIDTH_OPTION, c"Wii picture; 16:9|4:3"),
            (
                GRIP_OPTION,
                c"Wii controls; Wii Remote and Nunchuk|Wii Remote|Wii Remote sideways|GameCube controller",
            ),
        ];
    /// How a Wii Remote is held. The others count from the next start.
    const OPTIONS_CHANGE: bool = true;

    fn load(_: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        None
    }

    fn start(startup: &Startup<'_>) -> Result<Self, String> {
        let path = startup.content.path.ok_or("The game has no file.")?;
        let scale = (startup.option)(SCALE_OPTION)
            .and_then(|scale| scale.trim_end_matches('x').parse().ok())
            .unwrap_or(1);
        let wide = (startup.option)(WIDTH_OPTION).is_none_or(|picture| picture != "4:3");
        let mut player = Self::open(path.as_ref(), scale, wide)?;
        player.options_changed(startup.option);
        Ok(player)
    }

    fn av_info(player: Option<&Self>) -> AvInfo {
        let [width, height] = player.map_or([640, 480], |player| player.shown.size);
        let scale = player.map_or(1, |player| player.scale as usize);
        let fifty = player.is_some_and(Self::is_pal);
        let wide = player.is_some_and(|player| player.console.is_wide());
        AvInfo {
            width,
            height,
            max_width: 720 * scale,
            max_height: 576 * scale,
            aspect_ratio: if wide { 16.0 / 9.0 } else { 4.0 / 3.0 },
            fps: if fifty { 50.0 } else { 60_000.0 / 1001.0 },
            sample_rate: RATE,
        }
    }

    fn is_pal(&self) -> bool {
        self.console.hw.fifty()
    }

    fn ports(_: &[c_uint; MAX_PORTS]) -> usize {
        4
    }

    fn options_changed(&mut self, option: &dyn Fn(&CStr) -> Option<String>) {
        self.grip = option(GRIP_OPTION).map_or(Grip::default(), |name| Grip::of(&name));
    }

    fn reset(&mut self) {
        Self::reset(self);
    }

    fn step(&mut self, input: &Input, _: Outputs) {
        self.console.hold_remotes(input, self.grip);
        // The Wii has the sockets too, but nobody holds two controllers.
        let uses_pads = self.console.wii.is_none() || self.grip == Grip::Nothing;
        for (port, pad) in self.console.hw.pads.iter_mut().enumerate() {
            let pressed = |button: usize| input.pads[port] >> button & 1 != 0;
            pad.plugged = input.devices[port] != NO_DEVICE && uses_pads;
            pad.buttons = PAD_BITS
                .iter()
                .enumerate()
                .filter(|(button, _)| pressed(*button))
                .fold(0, |buttons, (_, bit)| buttons | bit);
            for (side, click) in CLICKS.into_iter().enumerate() {
                let far = input.triggers[port][side];
                let far = trigger(far, pressed(12 + side), pressed(14 + side));
                pad.triggers[side] = far;
                if far >= CLICK_FROM {
                    pad.buttons |= click;
                }
            }
            let [right, down, c_right, c_down] = input.sticks[port];
            pad.stick = stick(right, down);
            pad.c_stick = stick(c_right, c_down);
        }
        self.run_field();
    }

    fn picture(&mut self) -> Picture<'_> {
        let [width, height] = self.shown.size;
        // A page has the picture on its canvas.
        let on_canvas = cfg!(target_arch = "wasm32");
        Picture {
            pixels: if on_canvas { &[] } else { &self.shown.pixels },
            width,
            height,
            stride: width,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.sound
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Work => &mut self.console.ram,
            _ => &mut [],
        }
    }

    fn message(&mut self) -> Option<String> {
        self.message.take()
    }

    fn save_file(&mut self) -> Option<(&'static str, &mut [u8])> {
        let card = self.console.exi.cards[0].as_mut()?;
        Some((CARD_FILE, card.data_mut()))
    }

    /// A Wii game's saves, which `saves` reads and writes.
    fn own_save_file(&mut self) -> Option<&mut [u8]> {
        let wii = self.console.wii.as_ref()?;
        Some(self.saves.show(&wii.ios))
    }

    fn own_save_file_name(&self) -> Option<&'static str> {
        self.console.wii.as_ref()?;
        self.saves.file_name()
    }

    fn set_save_directory(&mut self, directory: &Path) {
        self.use_folder(directory);
    }

    fn kept_files_version(&self) -> u32 {
        self.saves.version()
    }

    fn kept_files(&self) -> Vec<KeptFile<'_>> {
        self.saves.kept_files()
    }

    fn set_kept_files(&mut self, files: &[KeptFile<'_>]) -> Result<(), String> {
        match &mut self.console.wii {
            Some(wii) => self.saves.take_in(&mut wii.ios, files),
            None => Ok(()),
        }
    }

    fn discs(&mut self) -> Option<&mut dyn DiscDrive> {
        Some(self)
    }

    /// One motor, which is as slow as the strong one of other controllers.
    fn rumble(&self) -> [[u16; 2]; MAX_PORTS] {
        let mut rumble = [[0; 2]; MAX_PORTS];
        for (port, strengths) in rumble.iter_mut().enumerate().take(4) {
            let wii = self.console.wii.as_ref();
            if self.console.shakes(port) || wii.is_some_and(|wii| wii.ios.radio.rumbles(port)) {
                strengths[0] = 0xFFFF;
            }
        }
        rumble
    }
}

impl DiscDrive for Player {
    fn count(&self) -> usize {
        self.discs.len()
    }

    fn index(&self) -> usize {
        self.disc
    }

    fn select(&mut self, index: usize) -> bool {
        let can = self.console.is_open() && index < self.discs.len();
        if can {
            self.disc = index;
        }
        can
    }

    fn is_open(&self) -> bool {
        self.console.is_open()
    }

    fn set_open(&mut self, open: bool) {
        if open {
            self.console.open_lid();
            return;
        }
        let disc = Disc::open(&self.discs[self.disc]);
        if let Err(error) = &disc {
            self.message = Some(error.to_string());
        }
        self.console.close_lid(disc.ok());
    }

    fn label(&self, index: usize) -> Option<String> {
        let name = self.discs.get(index)?.file_stem()?;
        Some(name.to_string_lossy().into_owned())
    }
}

nostyra_core_kit::export_libretro_core!(Player);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_reach_their_ends() {
        assert_eq!(stick(0x7FFF, 0x7FFF), [228, 28]);
        assert_eq!(stick(-0x8000, 0), [28, 128]);
        assert_eq!(trigger(0x7FFF, true, false), 0xFF);
        assert_eq!(trigger(0, true, false), 0xFF);
        assert_eq!(trigger(0x2000, true, false), 0x40);
        assert!(trigger(0, false, true) < CLICK_FROM);
        assert_eq!(trigger(0, false, false), 0);
    }

    #[test]
    fn the_options_have_the_names_of_the_grips() {
        let option = Player::OPTIONS
            .iter()
            .find(|(name, _)| *name == GRIP_OPTION);
        let text = option
            .and_then(|(_, text)| text.to_str().ok())
            .unwrap_or("");
        let names: Vec<&str> = text
            .trim_start_matches("Wii controls; ")
            .split('|')
            .collect();
        assert_eq!(names, Grip::NAMES.map(|(name, _)| name));
    }
}

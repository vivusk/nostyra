//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{
    local_time, AvInfo, Content, Input, Machine, Memory, Outputs, Picture, Startup,
};

use crate::console::{Console, ARM7, ARM9};
use crate::interrupts::line;
use crate::memory::{DTCM, DTCM_SIZE, MAIN, MAIN_SIZE};
use crate::sound::SAMPLE;
use crate::video::{HEIGHT, LINES, LINE_TIME, SCREEN, WIDTH};

const DRAWING_THREAD: &CStr = c"nostyra_nds_drawing_thread";
/// Folding the console, for a menu: games are to notice it, but no button does it by chance.
const LID: &CStr = c"nostyra_nds_lid";
/// Off where the frontend lays out the screens itself, and must know which half of the picture
/// is the lower one.
const SWAP: &CStr = c"nostyra_nds_swap_screens";

const CLOCK: f64 = 67_027_964.0;

/// libretro numbers of the buttons that press at the cursor (R2), blow into the microphone
/// while held (L3) and swap the screens (R3).
const BLOW: u16 = 14;
const TOUCH: u16 = 13;
const SWAP_SCREENS: u16 = 15;
/// The right stick moves the cursor by up to 4 pixels in a frame.
const DEAD_ZONE: i32 = 0x1800;
const STICK_DIVIDER: i32 = 32;
/// How many frames the cursor stays when nobody uses it.
const SHOWN: u8 = 120;

/// libretro numbers of the buttons in the order of KEYINPUT: A, B, Select, Start, right,
/// left, up, down, R, L.
const KEYS: [u16; 10] = [8, 0, 2, 3, 7, 6, 4, 5, 11, 10];
/// X and Y, the first bits of EXTKEYIN.
const MORE_KEYS: [u16; 2] = [9, 1];
/// The bit of EXTKEYIN for a folded console.
const FOLDED: u16 = 0x80;

fn collect(pad: u16, buttons: &[u16]) -> u16 {
    let pressed = buttons.iter().enumerate();
    pressed.fold(0, |keys, (i, button)| keys | (pad >> button & 1) << i)
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_nds";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"nds|dsi|ids";
    const BUTTONS: c_uint = 16;
    const HAS_STICKS: bool = true;
    const HAS_POINTER: bool = true;

    const OPTIONS: &'static [(&'static CStr, &'static CStr)] = &[
        (
            DRAWING_THREAD,
            c"Draw on a second processor; enabled|disabled",
        ),
        (LID, c"Lid of the console; open|closed"),
        (SWAP, c"Swap the screens with R3; enabled|disabled"),
    ];
    const OPTIONS_CHANGE: bool = true;

    fn load(_: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        None
    }

    fn start(startup: &Startup<'_>) -> Result<Self, String> {
        let mut console = Self::start(startup.content.data)?;
        console.options_changed(startup.option);
        Ok(console)
    }

    fn av_info(_: Option<&Self>) -> AvInfo {
        AvInfo {
            width: WIDTH,
            height: HEIGHT,
            max_width: WIDTH,
            max_height: HEIGHT,
            aspect_ratio: WIDTH as f32 / HEIGHT as f32,
            fps: CLOCK / (LINE_TIME * u64::from(LINES)) as f64,
            sample_rate: CLOCK / SAMPLE as f64,
        }
    }

    fn options_changed(&mut self, option: &dyn Fn(&CStr) -> Option<String>) {
        let draws = option(DRAWING_THREAD).as_deref() != Some("disabled");
        self.raster.draw_on_a_thread(draws);
        self.is_closed = option(LID).as_deref() == Some("closed");
        self.never_swaps = option(SWAP).as_deref() == Some("disabled");
    }

    fn reset(&mut self) {
        if let Ok(mut console) = Self::start(&self.rom) {
            std::mem::swap(&mut console.card.backup, &mut self.card.backup);
            console.card.backup.reset();
            console.raster.draw_on_a_thread(self.raster.wants_thread());
            console.is_closed = self.is_closed;
            console.never_swaps = self.never_swaps;
            // The frontend knows where the memory lies.
            let Console { memory, .. } = &console;
            self.memory.bytes.copy_from_slice(&memory.bytes[..]);
            let bytes = std::mem::replace(&mut self.memory.bytes, crate::memory::zeroed());
            *self = console;
            self.memory.bytes = bytes;
        }
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        let pad = input.pads[0];
        let folded = self.keys[1] & FOLDED;
        self.keys = [
            0x3FF & !collect(pad, &KEYS),
            0x7F & !collect(pad, &MORE_KEYS) | folded,
        ];
        for side in [ARM9, ARM7] {
            self.look_at_keys(side);
        }
        self.touch(pad, input);
        self.fold(self.is_closed);
        self.spi.blows = pad >> BLOW & 1 != 0;
        self.rtc.set_host_time(local_time());
        self.is_visible = outputs.video;
        self.is_heard = outputs.audio;
        self.audio.clear();
        self.run_frame();
        if self.card.backup.refuses_now() {
            let reason = "This game cannot save here: the memory of its card is too large.";
            self.message = Some(reason.into());
        }
        if self.kept.asleep {
            self.show_sleep();
        }
        if outputs.video {
            self.draw_cursor();
        }
    }

    fn picture(&mut self) -> Picture<'_> {
        Picture {
            pixels: &self.picture,
            width: WIDTH,
            height: HEIGHT,
            stride: WIDTH,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.audio
    }

    fn message(&mut self) -> Option<String> {
        self.message.take()
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Battery => self.card.backup.memory(),
            Memory::Clock => &mut [],
            Memory::Work => &mut self.memory.bytes[MAIN..MAIN + MAIN_SIZE],
        }
    }

    /// Main memory and the ARM9's fast one for data. That one lies wherever the program puts it;
    /// rcheevos looks for it at an address where nothing else is.
    fn memory_map(&mut self, add: &mut dyn FnMut(u32, &mut [u8])) {
        let (main, others) = self.memory.bytes[MAIN..].split_at_mut(MAIN_SIZE);
        add(0x0200_0000, main);
        let dtcm = DTCM - MAIN - MAIN_SIZE;
        add(0x0E00_0000, &mut others[dtcm..dtcm + DTCM_SIZE]);
    }
}

impl Console {
    /// The pen: a finger or the mouse on the lower screen, or the button that presses at the
    /// cursor, which the right stick moves.
    fn touch(&mut self, pad: u16, input: &Input) {
        let is_new = pad >> SWAP_SCREENS & 1 != 0 && !self.swap_was_pressed;
        self.swap_was_pressed = pad >> SWAP_SCREENS & 1 != 0;
        // A state may come from a computer where the user had swapped them.
        self.swaps_screens = (self.swaps_screens ^ is_new) && !self.never_swaps;

        let cursor = &mut self.cursor;
        let [_, _, right, down] = input.sticks[0].map(i32::from);
        let moves = right.abs().max(down.abs()) > DEAD_ZONE;
        let presses = pad >> TOUCH & 1 != 0;
        cursor.shown = if moves || presses {
            SHOWN
        } else {
            cursor.shown.saturating_sub(1)
        };
        if moves {
            let most = [WIDTH, SCREEN].map(|size| (size as i32) * 256 - 1);
            cursor.x = (cursor.x + right / STICK_DIVIDER).clamp(0, most[0]);
            cursor.y = (cursor.y + down / STICK_DIVIDER).clamp(0, most[1]);
        }
        let pointed = input.pointer.and_then(|[x, y]| {
            let to_pixels =
                |at: i16, size: usize| (i32::from(at) + 0x7FFF).max(0) as usize * size / 0xFFFF;
            let (x, y) = (to_pixels(x, WIDTH), to_pixels(y, HEIGHT));
            let first = if self.swaps_screens { 0 } else { SCREEN };
            let y = y.checked_sub(first).filter(|&y| y < SCREEN)?;
            Some([x.min(WIDTH - 1) as u8, y as u8])
        });
        let pressed = presses.then_some([cursor.x, cursor.y].map(|at| (at >> 8) as u8));
        let pen = pointed.or(pressed);
        self.spi.pressed = pen.is_some();
        self.spi.pen = pen.unwrap_or(self.spi.pen);
        // Bit 6 of EXTKEYIN is 0 while the pen is down.
        self.keys[1] = self.keys[1] & !0x40 | u16::from(pen.is_none()) << 6;
    }

    /// Both screens are dark, and nothing is heard until the end of the frame.
    fn show_sleep(&mut self) {
        if self.is_visible {
            self.picture.fill(0);
        }
        if self.is_heard {
            let samples = LINE_TIME * u64::from(LINES) / SAMPLE;
            self.audio.resize(2 * samples as usize, 0);
        }
    }

    /// Folds or unfolds the console. Programs notice the first themselves; the second wakes
    /// them up. That goes also for one that falls asleep a little after it was unfolded again.
    fn fold(&mut self, folds: bool) {
        let was_folded = self.keys[1] & FOLDED != 0;
        self.keys[1] = self.keys[1] & !FOLDED | if folds { FOLDED } else { 0 };
        if !folds && (was_folded || self.kept.asleep) {
            self.request(ARM7, line::HINGE);
        }
    }

    /// A small cross in inverted colours.
    fn draw_cursor(&mut self) {
        if self.cursor.shown == 0 {
            return;
        }
        let first = if self.swaps_screens { 0 } else { SCREEN };
        let lower = &mut self.picture[WIDTH * first..WIDTH * (first + SCREEN)];
        let (x, y) = (self.cursor.x >> 8, self.cursor.y >> 8);
        let arms = (-4i32..=4).flat_map(|i| [(i, 0), (0, i)]);
        for (right, down) in arms.filter(|&at| at != (0, 0)) {
            let (x, y) = ((x + right) as usize, (y + down) as usize);
            if x < WIDTH && y < SCREEN {
                lower[WIDTH * y + x] ^= 0xFF_FFFF;
            }
        }
    }
}

nostyra_core_kit::export_libretro_core!(Console);

#![allow(clippy::unwrap_used)] // test code: panics are the failure signal

use std::path::{Path, PathBuf};

use libretro_host::{CoreSession, NullAudioSink, PixelFormat, SessionConfig};
use libretro_host::{VideoFrame, VideoSink};
use system_catalog::{NOSTYRA_GAMECUBE, NOSTYRA_N64, NOSTYRA_NDS, NOSTYRA_PSX, NOSTYRA_SNES};

use super::*;
use crate::mobile_pad_input::PadInput;

const Z: u32 = 1 << 12;
const DS_PICTURE: [u32; 2] = [256, 384];

/// How the core finds the pixel again (`Console::touch` of nostyra-nds).
fn pixel(pointer: [i16; 2]) -> [i32; 2] {
    let at = |value: i16, size: i32| (i32::from(value) + 0x7FFF).max(0) * size / 0xFFFF;
    [at(pointer[0], 256), at(pointer[1], 384) - 192]
}

#[test]
fn mobile_pen_reaches_every_pixel_of_the_lower_screen() {
    for y in 0..192 {
        for x in 0..256 {
            let pointer = pen_pointer(&NOSTYRA_NDS, [x, y], DS_PICTURE).unwrap();
            assert_eq!(pixel(pointer), [x, y]);
        }
    }
    for (outside, edge) in [
        ([-1, -1], [0, 0]),
        ([256, 192], [255, 191]),
        ([i32::MIN, 90], [0, 90]),
        ([90, i32::MAX], [90, 191]),
    ] {
        let pointer = pen_pointer(&NOSTYRA_NDS, outside, DS_PICTURE).unwrap();
        assert_eq!(pixel(pointer), edge, "{outside:?}");
    }
    assert_eq!(pen_pointer(&NOSTYRA_N64, [1, 1], [320, 240]), None);
}

#[test]
fn mobile_c_buttons_are_the_right_stick() {
    const UP: u32 = 1 << 16;
    const DOWN: u32 = 1 << 17;
    const LEFT: u32 = 1 << 18;
    const RIGHT: u32 = 1 << 19;
    const MAX: i16 = i16::MAX;
    let own = [-5000, 7000, 300, -400];
    for (buttons, right) in [
        (0, [300, -400]),
        (UP, [0, -MAX]),
        (DOWN, [0, MAX]),
        (LEFT, [-MAX, 0]),
        (RIGHT, [MAX, 0]),
        (UP | RIGHT, [MAX, -MAX]),
        (UP | DOWN | LEFT, [-MAX, 0]),
        (0xFFFF, [300, -400]),
    ] {
        let sticks = sticks_with_c_buttons(buttons, own);
        assert_eq!(sticks, [-5000, 7000, right[0], right[1]], "{buttons:#x}");
    }
    // Z, the stick and a C button together, as the core asks for them.
    let mut pad = PadInput::new(Z | LEFT, own, true, None);
    assert_eq!(pad.state(0, 1, 0, 12), 1);
    assert_eq!(pad.state(0, 1, 0, 18), 0, "no button of a RetroPad");
    let axes = [(0, 0), (0, 1), (1, 0), (1, 1)].map(|(stick, axis)| pad.state(0, 5, stick, axis));
    assert_eq!(axes, [-5000, 7000, -MAX, 0]);
    pad = PadInput::new(Z, own, true, None);
    assert_eq!(pad.state(0, 5, 1, 0), 300);
}

#[test]
fn mobile_lid_only_where_the_console_had_one() {
    assert_eq!(
        [true, false].map(|closed| lid_option(&NOSTYRA_NDS, closed)),
        ["closed", "open"].map(|value| Some(("nostyra_nds_lid", value)))
    );
    for core in [NOSTYRA_N64, NOSTYRA_PSX, NOSTYRA_SNES] {
        assert_eq!(lid_option(&core, true), None);
    }
}

#[test]
fn mobile_wii_remote_is_held_in_four_ways() {
    let ways = [0, 1, 2, 3, 4].map(|index| Some(grip_option(&NOSTYRA_GAMECUBE, index)?.1));
    let names = [
        "Wii Remote and Nunchuk",
        "Wii Remote",
        "Wii Remote sideways",
        "GameCube controller",
    ];
    assert_eq!(ways[..4], names.map(Some));
    assert_eq!(ways[4], None);
    assert_eq!(grip_option(&NOSTYRA_NDS, 0), None);
}

/// The colour in the middle of the lower half.
struct Lower([u8; 3]);

impl VideoSink for Lower {
    fn frame(&mut self, frame: &VideoFrame<'_>) {
        assert_eq!(frame.format, PixelFormat::Xrgb8888);
        let at = 4 * (frame.width as usize / 2 + 40);
        let row = frame.row(frame.height * 7 / 8);
        self.0 = [row[at + 2], row[at + 1], row[at]];
    }
    fn dupe(&mut self, _: u32, _: u32) {}
}

fn repo(path: &str) -> PathBuf {
    let launcher = Path::new(env!("CARGO_MANIFEST_DIR"));
    launcher.join("../../..").join(path)
}

/// Starts the core as a phone does; `None`, with a note, when it was not built.
fn start(core: &CoreSpec, rom: &str, folder: &Path) -> Option<CoreSession> {
    let tests = std::env::current_exe().unwrap();
    let file = format!(
        "{}{}.{}",
        std::env::consts::DLL_PREFIX,
        core.library_stem,
        std::env::consts::DLL_EXTENSION
    );
    let library = tests.ancestors().nth(2).unwrap().join(file);
    if !library.exists() {
        let required = std::env::var("NOSTYRA_REQUIRE_OWN_CORES").is_ok_and(|value| value == "1");
        assert!(!required, "missing: {library:?}");
        eprintln!("skipped: missing {library:?}");
        return None;
    }
    let options = system_catalog::mobile_core_options(core.id).iter();
    let options: Vec<_> = options
        .map(|&(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    let session = CoreSession::load(SessionConfig {
        core_path: &library,
        rom_path: &repo("test-assets/roms").join(rom),
        system_dir: folder,
        save_dir: folder,
        rom_data: None,
        staging_dir: None,
        core_options: &options,
        hw_render: None,
        keep_library_loaded: false,
        stage_content: false,
        rumble: false,
    });
    Some(session.unwrap())
}

/// One after the other: a process has one core session at a time.
#[test]
fn mobile_controls_reach_our_nintendo_cores() {
    let _one = crate::mobile_psx_core_tests::one_session_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let run = |session: &mut CoreSession, input: &mut PadInput| {
        let mut lower = Lower([0; 3]);
        for _ in 0..8 {
            let result = session.run_frame(&mut lower, &mut NullAudioSink::default(), input);
            result.unwrap();
        }
        lower.0
    };
    if let Some(mut ds) = start(&NOSTYRA_NDS, "nostyra-test.nds", folder.path()) {
        let geometry = ds.av_info().geometry;
        let size = [geometry.base_width, geometry.base_height];
        assert_eq!(size, DS_PICTURE);
        let mut touch = |at: Option<[i32; 2]>, buttons: u32| {
            let pen = at.and_then(|at| pen_pointer(&NOSTYRA_NDS, at, size));
            run(&mut ds, &mut PadInput::new(buttons, [0; 4], true, pen))
        };
        for _ in 0..8 {
            touch(None, 0);
        }
        assert!(touch(None, 0)[2] > 200, "blue without the pen");
        // The program shows where the pen is: red = x / 8, green = y / 8, five bits each.
        for at in [[4, 4], [250, 4], [4, 186], [250, 186], [100, 60]] {
            for buttons in [0, 1, 1 << 15] {
                let [red, green, blue] = touch(Some(at), buttons);
                let near = |colour: u8, at: i32| (i32::from(colour >> 3) - at / 8).abs() <= 1;
                let fits = near(red, at[0]) && near(green, at[1]) && blue < 8;
                assert!(fits, "{at:?} with {buttons:#x}: {:?}", [red, green, blue]);
            }
        }
        assert!(touch(None, 0)[2] > 200, "lifted");
    }
    if let Some(mut n64) = start(&NOSTYRA_N64, "nostyra-test.z64", folder.path()) {
        let mut tilt = |x: i16| {
            let mut input = PadInput::new(Z | 1 << 18, [x, 0, 0, 0], true, None);
            let mut colour = [0; 3];
            for _ in 0..4 {
                colour = run(&mut n64, &mut input);
            }
            colour
        };
        assert!(tilt(0)[0] < 64, "blue");
        assert!(tilt(i16::MAX).iter().all(|&part| part > 200), "white");
    }
}

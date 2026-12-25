//! What the frontend sees of the console: controllers, memory, and both memory cards.
#![allow(clippy::unwrap_used, unsafe_code)]

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_uint, c_void, CString};
use std::path::Path;
use std::rc::Rc;

use content_file_source::{with_source, MemoryFiles};
use nostyra_core_kit::frontend::Frontend;
use nostyra_core_kit::libretro_types::{
    GameInfo, DEVICE_JOYPAD, ENV_GET_SAVE_DIRECTORY, ENV_SET_PIXEL_FORMAT, MEMORY_SAVE_FILE,
    MEMORY_SAVE_RAM,
};
use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use crate::card::{Card, SIZE};
use crate::card_program::{card_program, PROGRESS};
use crate::console::Console;
use crate::pad::Kind;
use crate::test_programs::{console_with_discs, state};

const STICKS_ON: c_uint = 517;

fn sticks_are_on(console: &Console, port: usize, slot: usize) -> bool {
    console.ports[port].pads[slot].uses_sticks()
}

#[test]
fn the_analog_button_is_the_players() {
    let mut console = console_with_discs(false);
    for (player, port) in [(0, 0), (1, 1)] {
        assert!(!sticks_are_on(&console, port, 0));
        console.device_changed(player, STICKS_ON);
        assert!(sticks_are_on(&console, port, 0));
    }
    console.device_changed(0, DEVICE_JOYPAD);
    let on = [0, 1].map(|port| sticks_are_on(&console, port, 0));
    assert_eq!(on, [false, true]);
    // Behind an adaptor, the players at it come first.
    console.plug(Kind::DualShock, [true, false]);
    for player in [2, 4, 7] {
        console.device_changed(player, STICKS_ON);
    }
    let on = [0, 1, 2, 3].map(|slot| sticks_are_on(&console, 0, slot));
    assert_eq!(on, [false, false, true, false]);
    assert!(sticks_are_on(&console, 1, 0));
    // Pulling a controller out is not pressing its button, and a digital one has none.
    console.device_changed(2, 0);
    assert!(sticks_are_on(&console, 0, 2));
    console.plug(Kind::Digital, [false; 2]);
    console.device_changed(0, STICKS_ON);
    assert!(!sticks_are_on(&console, 0, 0));
    // The option that has it pressed from the start, which a reset does not change.
    console.plug(Kind::Analog, [false; 2]);
    assert!(sticks_are_on(&console, 0, 0));
    console.reset();
    assert!(sticks_are_on(&console, 0, 0));
}

#[test]
fn a_state_brings_back_what_the_game_chose() {
    let mut console = console_with_discs(false);
    let off = state(&mut console);
    console.device_changed(0, STICKS_ON);
    let on = state(&mut console);
    let mut input = Input::NONE;
    input.devices[0] = STICKS_ON;
    let nothing = Outputs {
        video: false,
        audio: false,
    };
    assert!(console.load_state(&off));
    // The device goes along with every frame, and is no reason to press the button again.
    console.step(&input, nothing);
    assert!(!sticks_are_on(&console, 0, 0));
    assert!(console.load_state(&on));
    input.devices[0] = DEVICE_JOYPAD;
    console.step(&input, nothing);
    assert!(sticks_are_on(&console, 0, 0));
}

#[test]
fn the_left_stick_is_the_cross_while_the_sticks_are_off() {
    let nothing = Outputs {
        video: false,
        audio: false,
    };
    // The controller's bits: up, right, down and left from 4 on, 0 while pressed.
    for (stick, pressed) in [
        ([0, 0], 0),
        ([16_382, -16_382], 0),
        ([16_383, -16_383], 0x30),
        ([i16::MIN, i16::MAX], 0xC0),
    ] {
        for kind in [Kind::DualShock, Kind::Digital, Kind::Analog] {
            let mut console = console_with_discs(false);
            console.plug(kind, [false; 2]);
            let mut input = Input::NONE;
            input.sticks[1] = [stick[0], stick[1], i16::MAX, i16::MAX];
            console.step(&input, nothing);
            let expected = if kind == Kind::Analog { 0 } else { pressed };
            let found = [0, 1].map(|port: usize| !console.ports[port].pads[0].buttons);
            assert_eq!(found, [0, expected], "{kind:?} {stick:?}");
        }
    }
}

/// `consoleinfo.c` of rcheevos has RAM at 0 and the scratchpad, at 0x200000 for
/// achievements, at 0x1F800000.
#[test]
fn the_memory_map_stays_where_it_is() {
    let blocks = |console: &mut Console| {
        let mut blocks = Vec::new();
        console.memory_map(&mut |start, block| blocks.push((start, block.len(), block.as_ptr())));
        blocks
    };
    let mut console = console_with_discs(false);
    let before = blocks(&mut console);
    let places: Vec<_> = before
        .iter()
        .map(|&(start, size, _)| (start, size))
        .collect();
    assert_eq!(places, [(0, 0x20_0000), (0x1F80_0000, 0x400)]);
    let saved = state(&mut console);
    console.reset();
    assert_eq!(blocks(&mut console), before, "after a reset");
    assert!(console.load_state(&saved));
    assert_eq!(blocks(&mut console), before, "after a state");
    console.poke32(0x1F80_0004, 0x0403_0201);
    let mut bytes = Vec::new();
    console.memory_map(&mut |_, block| bytes = block[4..8].to_vec());
    assert_eq!(bytes, [1, 2, 3, 4]);
}

thread_local! {
    static FOLDER: RefCell<CString> = RefCell::default();
    static PAD: Cell<u16> = const { Cell::new(0) };
}

unsafe extern "C" fn environment(command: c_uint, data: *mut c_void) -> bool {
    if command == ENV_GET_SAVE_DIRECTORY {
        let folder = FOLDER.with_borrow(|folder| folder.as_ptr());
        // SAFETY: the kit passes a place for a pointer with this command.
        unsafe { data.cast::<*const c_char>().write(folder) };
    }
    [ENV_GET_SAVE_DIRECTORY, ENV_SET_PIXEL_FORMAT].contains(&command)
}

unsafe extern "C" fn input_state(port: c_uint, device: c_uint, _: c_uint, id: c_uint) -> i16 {
    i16::from(port == 0 && device == DEVICE_JOYPAD && PAD.get() >> id & 1 != 0)
}

/// The program that saves on both cards, as a frontend runs it.
struct Session(Frontend<Console>);

impl Session {
    fn start(folder: &Path) -> Self {
        FOLDER.set(CString::new(folder.to_str().unwrap()).unwrap());
        PAD.set(0);
        let mut frontend = Frontend::new();
        frontend.set_environment(Some(environment));
        frontend.set_input_state(Some(input_state));
        let game = GameInfo {
            path: c"saves.exe".as_ptr(),
            data: std::ptr::null(),
            size: 0,
            meta: std::ptr::null(),
        };
        let mut files = MemoryFiles::new();
        files.insert("saves.exe", card_program());
        // SAFETY: the path is a C string.
        let is_loaded = with_source(Rc::new(files), || unsafe { frontend.load_game(&game) });
        assert!(is_loaded);
        let mut session = Self(frontend);
        session.run(30);
        session
    }

    fn run(&mut self, frames: usize) {
        for _ in 0..frames {
            self.0.run();
        }
    }

    fn save_state(&mut self) -> Vec<u8> {
        let mut state = vec![0_u8; self.0.state_size()];
        // SAFETY: a buffer of that size.
        assert!(unsafe { self.0.save_state(state.as_mut_ptr().cast(), state.len()) });
        state
    }

    fn load_state(&mut self, state: &[u8]) {
        // SAFETY: a buffer of that size.
        assert!(unsafe { self.0.load_state(state.as_ptr().cast(), state.len()) });
    }

    /// Frames with the one after them shown, too, from a state that is taken back.
    fn run_ahead(&mut self, frames: usize) {
        for _ in 0..frames {
            self.run(1);
            let state = self.save_state();
            self.run(1);
            self.load_state(&state);
        }
    }

    fn card(&mut self, id: c_uint) -> Vec<u8> {
        let (data, size) = self.0.memory(id);
        assert_eq!(size, SIZE);
        // SAFETY: the frontend's pointer to a block of that size.
        unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) }.to_vec()
    }

    /// Both cards are empty but for the program's number.
    fn assert_progress(&mut self, number: u8, when: &str) {
        for id in [MEMORY_SAVE_RAM, MEMORY_SAVE_FILE] {
            assert!(self.card(id) == card(number), "{when}: card {id:#x}");
        }
    }
}

/// A card after the program has saved that often.
fn card(number: u8) -> Vec<u8> {
    let mut card = Card::new().data.to_vec();
    card[PROGRESS].fill(number);
    card
}

fn folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("nostyra-psx-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn both_cards_keep_what_was_saved_with_run_ahead() {
    let folder = folder("run-ahead");
    let file = folder.join("pcsx-card2.mcd");
    let mut session = Session::start(&folder);
    session.assert_progress(0, "new");
    for number in 1..=2 {
        PAD.set(1);
        // Released in the middle of the save.
        session.run_ahead(2);
        PAD.set(0);
        session.run_ahead(20);
        session.assert_progress(number, "after a save");
    }
    session.run_ahead(120);
    assert!(std::fs::read(&file).unwrap() == card(2), "while it runs");
    session.0.unload_game();
    assert!(std::fs::read(&file).unwrap() == card(2), "after the end");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn both_cards_follow_a_rewind() {
    let folder = folder("rewind");
    let file = folder.join("pcsx-card2.mcd");
    let mut session = Session::start(&folder);
    let before = session.save_state();
    PAD.set(1);
    session.run(1);
    let while_saving = session.save_state();
    session.run(1);
    PAD.set(0);
    session.run(20);
    let after = session.save_state();
    session.run(180);
    assert!(std::fs::read(&file).unwrap() == card(1));

    // Not as far as the save: it stays.
    session.load_state(&after);
    session.run(180);
    session.assert_progress(1, "rewound to after the save");
    assert!(std::fs::read(&file).unwrap() == card(1));
    // Into it: the program finishes it.
    session.load_state(&while_saving);
    session.run(180);
    session.assert_progress(1, "rewound into the save");
    // Past it: it never happened, in the file, too, and saving again works.
    session.load_state(&before);
    session.run(180);
    session.assert_progress(0, "rewound to before the save");
    session.0.unload_game();
    assert!(std::fs::read(&file).unwrap() == card(0));
    let mut session = Session::start(&folder);
    PAD.set(1);
    session.run(20);
    session.assert_progress(1, "saved again");
    session.0.unload_game();
    assert!(std::fs::read(&file).unwrap() == card(1));
    std::fs::remove_dir_all(&folder).unwrap();
}

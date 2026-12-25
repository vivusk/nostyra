//! Our PlayStation core with the parts a phone session is made of. Here: a phone and a
//! session for the tests in the child modules.
//! One session at a time; skipped, with a note, when a core was not built or fetched
//! (`NOSTYRA_REQUIRE_OWN_CORES=1`: a missing core of ours fails).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};

use libretro_host::{
    CoreSession, NullAudioSink, NullVideoSink, SessionConfig, RETRO_DEVICE_JOYPAD,
};
use system_catalog::{CoreSource, CoreSpec, NOSTYRA_PSX, PSX};
use tempfile::TempDir;

use crate::commands::resume_point::{read_resume_point, ResumeWarning};
use crate::commands::state_load_rule::StateLoadRule;
use crate::mobile_game_saves::GameSaves;
use crate::mobile_pad_input::{AnalogPad, PadInput};
use crate::mobile_state_slots::StateSlots;

#[path = "../../../../crates/nostyra-psx/tests/support/card_program.rs"]
mod card_program;
use card_program::{card_program, PROGRESS};

mod card_file_tests;
mod card_state_load_tests;
mod pad_and_refused_state_tests;
mod state_sync_tests;

const CARDS: [&str; 2] = [
    ipc_protocol::SRAM_FILE_NAME,
    ipc_protocol::SECOND_CARD_FILE_NAME,
];
const RESUME_POINT: i32 = -1;
const CROSS: u32 = 1;

fn repo(path: &str) -> PathBuf {
    let launcher = Path::new(env!("CARGO_MANIFEST_DIR"));
    launcher.join("../../..").join(path)
}

/// `target/<profile>`: the tests run from its `deps` folder.
fn built(file: &str) -> PathBuf {
    let tests = std::env::current_exe().unwrap();
    tests.ancestors().nth(2).unwrap().join(file)
}

fn library(core: &CoreSpec) -> PathBuf {
    let (prefix, ext) = (
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION,
    );
    match core.source {
        CoreSource::Buildbot => repo("cores").join(format!("{}.{ext}", core.library_stem)),
        CoreSource::Bundled => built(&format!("{prefix}{}.{ext}", core.library_stem)),
    }
}

/// The right to play, if everything is here. A process has one core session at a time.
fn ready(files: &[PathBuf]) -> Option<MutexGuard<'static, ()>> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let missing: Vec<_> = files.iter().filter(|file| !file.exists()).collect();
    if missing.is_empty() {
        return Some(ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner));
    }
    let required = std::env::var("NOSTYRA_REQUIRE_OWN_CORES").is_ok_and(|value| value == "1");
    assert!(!required, "missing: {missing:?}");
    eprintln!("skipped: missing {missing:?}");
    None
}

/// The tests on Android and iOS start the same program from a file.
#[test]
fn mobile_psx_card_program_file_is_up_to_date() {
    let file = repo("test-assets/roms/nostyra-test-psx-cards.exe");
    if std::env::var_os("NOSTYRA_WRITE_CARD_PROGRAM").is_some() {
        fs::write(&file, card_program()).unwrap();
    }
    let same = fs::read(&file).unwrap() == card_program();
    assert!(same, "run this test with NOSTYRA_WRITE_CARD_PROGRAM=1");
}

/// The folders of one game on a phone.
struct Phone {
    root: TempDir,
    rom: PathBuf,
    saves: PathBuf,
}

impl Phone {
    /// With the program that saves on both cards at every press of Cross.
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let rom = root.path().join("content.exe");
        fs::write(&rom, card_program()).unwrap();
        let saves = root.path().join("saves");
        Self { root, rom, saves }
    }

    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.root.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// What `GameSession::open` does.
    fn start(&self, core: &'static CoreSpec) -> Playing {
        fs::create_dir_all(&self.saves).unwrap();
        let journal = self.folder("journal");
        let mut saves = GameSaves::prepare(&self.saves, &journal, Some(core), &self.rom, None);
        let options: Vec<_> = core
            .fixed_options
            .iter()
            .chain(system_catalog::mobile_core_options(core.id))
            .map(|&(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        let mut session = CoreSession::load(SessionConfig {
            core_path: &library(core),
            rom_path: &self.rom,
            system_dir: &self.folder("system"),
            save_dir: &self.saves,
            rom_data: None,
            staging_dir: None,
            core_options: &options,
            hw_render: None,
            keep_library_loaded: false,
            stage_content: false,
            rumble: core.rumble,
        })
        .unwrap();
        saves.load_save(session.save_ram_mut().unwrap()).unwrap();
        if core.visible_save_file.is_some() {
            saves.core_loaded_its_file(session.save_file().unwrap());
        }
        let name = session.core_info().name.clone();
        let states = self.folder("states");
        let in_use = saves.writes_core_file();
        let slots =
            StateSlots::open(core.id, &self.saves, states, &self.rom, &name, in_use).unwrap();
        Playing {
            session,
            saves,
            slots,
        }
    }

    /// The number the game saved in each file.
    fn saved_numbers(&self) -> [u8; 2] {
        CARDS.map(|name| number_on(&fs::read(self.saves.join(name)).unwrap()))
    }

    fn continue_warnings(&self) -> Vec<ResumeWarning> {
        let rule = StateLoadRule::for_core(&NOSTYRA_PSX, None, None);
        read_resume_point(&self.saves, None, &rule)
            .expect("a resume point")
            .warnings
    }
}

fn number_on(card: &[u8]) -> u8 {
    let number = card[PROGRESS.start];
    assert!(card[PROGRESS].iter().all(|&byte| byte == number));
    number
}

struct Playing {
    session: CoreSession,
    saves: GameSaves,
    slots: StateSlots,
}

impl Playing {
    fn run(&mut self, buttons: u32, frames: u32) {
        let mut input = Pad(PadInput {
            buttons,
            sticks: [0; 4],
            analog: false,
        });
        for _ in 0..frames {
            self.session
                .run_frame(
                    &mut NullVideoSink::default(),
                    &mut NullAudioSink::default(),
                    &mut input,
                )
                .unwrap();
        }
    }

    /// The game saves on both cards.
    fn save_in_game(&mut self) {
        self.run(0, 30);
        self.run(CROSS, 5);
        self.run(0, 10);
    }

    /// What `GameSession::flush` does.
    fn flush(&mut self) {
        self.try_flush().unwrap();
    }

    fn try_flush(&mut self) -> Result<(), String> {
        let save = self.session.save_ram_mut().map(|save| save.to_vec());
        let card = self.saves.writes_core_file();
        let card = card.then(|| self.session.save_file().unwrap().to_vec());
        self.saves.flush(save, None, card)
    }

    fn numbers(&mut self) -> [u8; 2] {
        let first = number_on(self.session.save_ram_mut().unwrap());
        [first, number_on(self.session.save_file().unwrap())]
    }
}

/// `PadInput` for the tests on a computer, as `mobile_game_session` has it on phones.
struct Pad(PadInput);

impl libretro_host::InputSource for Pad {
    fn poll(&mut self) {}
    fn state(&mut self, port: u32, device: u32, index: u32, id: u32) -> i16 {
        self.0.state(port, device, index, id)
    }
}

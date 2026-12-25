//! Our PlayStation core through the runner's own classes: memory card 2 (a file the core
//! writes by itself) with resume points, run-ahead, rewind and netplay guests, disc
//! changes, states of other games, and a start without any BIOS file. One session at a time
//! under `CORE_LOCK`; skipped, with a note, when the core was not built.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::path::{Path, PathBuf};
use std::sync::{MutexGuard, PoisonError};

use libretro_host::{CoreSession, NullAudioSink, NullVideoSink};
use system_catalog::{NOSTYRA_PSX, PSX};
use tempfile::TempDir;

use crate::core_save_dir::CoreSaveDir;
use crate::game_save_data::GameSaveData;
use crate::real_core_session_loader::{core_built, how_to_get, load_session_in};
use crate::runner_data_paths::RunnerDataPaths;
use crate::runner_held_input::HeldInput;
use crate::runner_real_core_suite::{repo, scratch, CORE_LOCK};

#[path = "../../../crates/nostyra-psx/tests/support/card_program.rs"]
pub(crate) mod card_program;
use card_program::{card_program, PROGRESS};

mod disc_tests;
mod guest_card_tests;
mod measurements;
mod resume_point_tests;
mod rumble_tests;

const CARD_2: &str = ipc_protocol::SECOND_CARD_FILE_NAME;

/// The core for this test alone, if it was built.
fn core_for_test() -> Option<MutexGuard<'static, ()>> {
    let lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(NOSTYRA_PSX.id) {
        eprintln!("skipped: {}", how_to_get(NOSTYRA_PSX.id));
        return None;
    }
    Some(lock)
}

/// A game with a data folder of its own.
struct Game {
    data: TempDir,
    rom: PathBuf,
}

impl Game {
    fn new(rom: PathBuf) -> Self {
        let data = scratch("nostyra-psx");
        Self { data, rom }
    }

    /// The program that saves on both cards at every press of Cross.
    fn that_saves() -> Self {
        let mut game = Self::new(PathBuf::new());
        game.rom = game.data.path().join("saves.exe");
        std::fs::write(&game.rom, card_program()).unwrap();
        game
    }

    fn test_disc(extension: &str) -> Self {
        Self::new(repo(&format!(
            "test-assets/roms/nostyra-test-psx.{extension}"
        )))
    }

    fn paths(&self) -> RunnerDataPaths {
        let game = (&PSX, &NOSTYRA_PSX);
        RunnerDataPaths::resolve(Some(self.data.path()), &self.rom, game, Some("ab12")).unwrap()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.paths().saves_dir.join(name)
    }

    /// The session the runner starts; `own_saves`: local play, or the host's.
    fn start(&self, own_saves: bool) -> Playing {
        let paths = self.paths();
        let save_dir = CoreSaveDir::new(own_saves, &paths.saves_dir).unwrap();
        let dirs = (paths.system_dir.as_path(), save_dir.path());
        let mut session = load_session_in(NOSTYRA_PSX.id, &self.rom, dirs, &[], None);
        let mut saves = GameSaveData::load(&paths, &mut session, 0);
        saves.set_persist(own_saves);
        Playing {
            session,
            saves,
            _save_dir: save_dir,
        }
    }

    /// The number in both save files.
    fn saved_numbers(&self) -> [u8; 2] {
        ["save.srm", CARD_2].map(|name| number_on(&std::fs::read(self.file(name)).unwrap()))
    }
}

fn number_on(card: &[u8]) -> u8 {
    let number = card[PROGRESS.start];
    assert!(card[PROGRESS].iter().all(|&byte| byte == number));
    number
}

/// Fields in the order in which they go away: the core before its folder.
struct Playing {
    session: CoreSession,
    saves: GameSaveData,
    _save_dir: CoreSaveDir,
}

impl Playing {
    fn run(&mut self, held: HeldInput, frames: u32) {
        let mut input = held;
        for _ in 0..frames {
            self.session
                .run_frame(
                    &mut NullVideoSink::default(),
                    &mut NullAudioSink::default(),
                    &mut input,
                )
                .unwrap();
            self.saves.tick(&mut self.session);
        }
    }

    /// The game saves on both cards.
    fn save_in_game(&mut self) {
        self.run(HeldInput::None, 30);
        self.run(HeldInput::B, 5);
        self.run(HeldInput::None, 30);
    }

    fn numbers(&mut self) -> [u8; 2] {
        let first = number_on(self.session.save_ram_mut().unwrap());
        [first, number_on(self.session.save_file().unwrap())]
    }

    /// As at the end of a session: the runner's last flush, then the core closes.
    fn quit(mut self) {
        self.saves.flush(&mut self.session);
    }
}

fn crc_of(path: &Path) -> u32 {
    crc32fast::hash(&std::fs::read(path).unwrap())
}

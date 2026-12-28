//! Our PSP core through the runner's own classes: the memory stick (the game's save folder,
//! where the core writes files by itself), resume points and slots with their large states, and
//! what the core tells the player. One session at a time under `CORE_LOCK`; skipped, with a
//! note, when the core was not built.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::path::{Path, PathBuf};
use std::sync::{MutexGuard, PoisonError};

use ipc_protocol::{StateSidecar, StateSlotId};
use libretro_host::{CoreSession, NullAudioSink, NullInputSource};
use system_catalog::{NOSTYRA_PSP, PSP};
use tempfile::TempDir;
use video_renderer::RgbaFrameBuffer;

use crate::game_save_data::{GameSaveData, STATE_LOADED, STATE_SAVED};
use crate::real_core_session_loader::{core_built, how_to_get, load_session_in};
use crate::runner_data_paths::RunnerDataPaths;
use crate::runner_real_core_suite::{scratch, CORE_LOCK};
use save_program::{bytes_of, loading_program, saving_program, SAVE};

#[path = "nostyra_psp_session_tests/save_program_tests.rs"]
pub(crate) mod save_program;

const FIRST: &[u8; 16] = b"THE FIRST SAVE  ";
const SECOND: &[u8; 16] = b"THE SECOND SAVE ";

/// The core for this test alone, if it was built.
fn core_for_test() -> Option<MutexGuard<'static, ()>> {
    let lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(NOSTYRA_PSP.id) {
        eprintln!("skipped: {}", how_to_get(NOSTYRA_PSP.id));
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
    fn new() -> Self {
        let data = scratch("nostyra-psp");
        let rom = data.path().join("game.elf");
        Self { data, rom }
    }

    fn paths(&self) -> RunnerDataPaths {
        let game = (&PSP, &NOSTYRA_PSP);
        RunnerDataPaths::resolve(Some(self.data.path()), &self.rom, game, Some("ab12")).unwrap()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.paths().saves_dir.join(SAVE).join(name)
    }

    fn start(&self, program: &[u8]) -> Playing {
        std::fs::write(&self.rom, program).unwrap();
        let paths = self.paths();
        let dirs = (paths.system_dir.as_path(), paths.saves_dir.as_path());
        let mut session = load_session_in(NOSTYRA_PSP.id, &self.rom, dirs, &[], None);
        let saves = GameSaveData::load(&paths, &mut session, 0);
        Playing { session, saves }
    }

    /// A session without anything special.
    fn play(&self, program: &[u8]) -> [u8; 16] {
        let mut playing = self.start(program);
        playing.run(60);
        assert!(playing.session.take_core_messages().is_empty());
        let bytes = playing.bytes();
        playing.quit();
        bytes
    }
}

struct Playing {
    session: CoreSession,
    saves: GameSaveData,
}

impl Playing {
    fn run(&mut self, frames: u32) -> RgbaFrameBuffer {
        let mut frame = RgbaFrameBuffer::default();
        for _ in 0..frames {
            let mut audio = NullAudioSink::default();
            self.session
                .run_frame(&mut frame, &mut audio, &mut NullInputSource)
                .unwrap();
            self.saves.tick(&mut self.session);
        }
        frame
    }

    fn bytes(&mut self) -> [u8; 16] {
        bytes_of(self.session.system_ram().unwrap())
    }

    /// As at the end of a session: the runner's last flush, then the core closes.
    fn quit(mut self) {
        self.saves.flush(&mut self.session);
    }
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn psp_saves_are_plain_files_that_the_next_session_loads() {
    let Some(_lock) = core_for_test() else { return };
    let game = Game::new();
    for bytes in [FIRST, SECOND] {
        game.play(&saving_program(bytes));
        assert_eq!(read(&game.file("DATA.BIN")), bytes);
        assert!(read(&game.file("PARAM.SFO")).starts_with(b"\0PSF"));
        assert_eq!(game.play(&loading_program()), *bytes);
    }
    // Nothing is left of the way they were written.
    let mut names: Vec<_> = std::fs::read_dir(game.file(""))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["DATA.BIN", "PARAM.SFO"]);
}

/// The memory stick is not in the states: Continue has nothing to warn of.
#[test]
fn psp_states_are_large_and_take_no_save_back() {
    let Some(_lock) = core_for_test() else { return };
    let game = Game::new();
    let program = saving_program(FIRST);
    let mut playing = game.start(&program);
    let frame = playing.run(60);
    playing
        .saves
        .save_slot(&mut playing.session, StateSlotId::Auto, &frame, None)
        .unwrap();
    playing.saves.select_slot(3);
    let (session, saves) = (&mut playing.session, &mut playing.saves);
    assert_eq!(saves.save_state(session, &frame, None), STATE_SAVED);
    playing.quit();
    let states = game.paths().states_dir;
    let sidecar = read(&states.join("nostyra-auto.json"));
    let sidecar: StateSidecar = serde_json::from_slice(&sidecar).unwrap();
    // More than main memory, and what the registry lets a state have.
    let size = sidecar.state_len.unwrap();
    assert!((32 << 20..=NOSTYRA_PSP.max_state_bytes).contains(&size));
    let file = std::fs::metadata(states.join("nostyra-auto.state"));
    assert!(file.unwrap().len() < size / 2, "packed");
    assert_eq!((sidecar.sram_crc32, sidecar.save_file_crc32), (None, None));
    assert!(sidecar.card_files_crc32.is_empty());

    // A later session without a resume point at its end has saved.
    std::fs::write(game.file("DATA.BIN"), SECOND).unwrap();
    let mut playing = game.start(&program);
    let (session, saves) = (&mut playing.session, &mut playing.saves);
    saves.load_slot(session, StateSlotId::Auto).unwrap();
    playing.run(60);
    playing.saves.select_slot(3);
    let loaded = playing.saves.load_state(&mut playing.session).0;
    assert_eq!(loaded, STATE_LOADED);
    playing.run(60);
    assert!(playing.session.take_core_messages().is_empty());
    playing.quit();
    assert_eq!(read(&game.file("DATA.BIN")), SECOND);
}

/// One that is damaged, or that another program has made in its own way.
#[test]
fn a_psp_save_that_cannot_be_read_stays_and_the_player_is_told() {
    let Some(_lock) = core_for_test() else { return };
    let game = Game::new();
    std::fs::create_dir_all(game.file("")).unwrap();
    for name in ["DATA.BIN", "PARAM.SFO"] {
        std::fs::write(game.file(name), b"of another program").unwrap();
    }
    let mut playing = game.start(&saving_program(FIRST));
    playing.run(60);
    let messages = playing.session.take_core_messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].contains("does not save over it"),
        "{messages:?}"
    );
    playing.quit();
    for name in ["DATA.BIN", "PARAM.SFO"] {
        assert_eq!(read(&game.file(name)), b"of another program");
    }
}

#[test]
fn a_psp_state_of_another_game_is_refused_and_the_player_is_told() {
    let Some(_lock) = core_for_test() else { return };
    let game = Game::new();
    let mut playing = game.start(&saving_program(FIRST));
    let frame = playing.run(30);
    let (session, saves) = (&mut playing.session, &mut playing.saves);
    assert_eq!(saves.save_state(session, &frame, None), STATE_SAVED);
    playing.quit();
    let mut playing = game.start(&loading_program());
    playing.run(30);
    let slot = StateSlotId::Numbered(0);
    let refused = playing.saves.load_slot(&mut playing.session, slot);
    refused.expect_err("another program");
    playing.run(30);
    assert_eq!(playing.bytes(), *FIRST, "goes on as it was");
    assert_eq!(
        playing.session.take_core_messages(),
        ["This save state was made with another game."]
    );
    playing.quit();
}

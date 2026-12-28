//! Our GameCube and PlayStation 2 cores with the parts a phone session is made of: the memory
//! card or a Wii game's saves, which the core writes by itself and states hold. Skipped, with a note, when the core was not built
//! (`NOSTYRA_REQUIRE_OWN_CORES=1`: it fails). Needs a graphics card.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::fs::{self, File};
use std::path::PathBuf;

use ipc_protocol::{OWN_GAMECUBE_CARD_FILE_NAME, OWN_PS2_CARD_FILE_NAME, OWN_WII_SAVES_FILE_NAME};
use libretro_host::{CoreSession, NullAudioSink, NullInputSource, NullVideoSink, SessionConfig};
use system_catalog::{CoreSpec, GC, NOSTYRA_GAMECUBE, NOSTYRA_PS2, PS2, WII};
use tempfile::TempDir;

use crate::commands::resume_point::{read_resume_point, ResumeWarning};
use crate::commands::state_load_rule::StateLoadRule;
use crate::mobile_game_saves::{core_files, GameSaves};
use crate::mobile_psx_core_tests::{library, ready, repo};
use crate::mobile_save_pair::SavePair;
use crate::mobile_state_slots::StateSlots;

const RESUME_POINT: i32 = -1;

/// A program, and where its core saves.
struct Game {
    system: &'static str,
    core: &'static CoreSpec,
    program: &'static str,
    card: &'static str,
}

const GAMECUBE: Game = Game {
    system: GC.id,
    core: &NOSTYRA_GAMECUBE,
    program: "nostyra-test.dol",
    card: OWN_GAMECUBE_CARD_FILE_NAME,
};
const WII_GAME: Game = Game {
    system: WII.id,
    core: &NOSTYRA_GAMECUBE,
    program: "nostyra-test-wii.dol",
    card: OWN_WII_SAVES_FILE_NAME,
};
const PS2_GAME: Game = Game {
    system: PS2.id,
    core: &NOSTYRA_PS2,
    program: "nostyra-test-ps2.iso",
    card: OWN_PS2_CARD_FILE_NAME,
};

struct Phone {
    game: Game,
    root: TempDir,
    saves: PathBuf,
    rom: PathBuf,
    /// What the link in `rom` leads to, as with a game in a picked folder.
    _open: File,
}

struct Playing {
    session: CoreSession,
    saves: GameSaves,
    slots: StateSlots,
}

impl Phone {
    fn new(game: Game) -> Self {
        let root = tempfile::tempdir().unwrap();
        let saves = root.path().join("saves");
        fs::create_dir_all(&saves).unwrap();
        let program = repo("test-assets/roms").join(game.program);
        let rom = root
            .path()
            .join("content")
            .with_extension(program.extension().unwrap());
        let open = File::open(program).unwrap();
        content_file_source::link_to_descriptor(&open, &rom).unwrap();
        Self {
            game,
            root,
            saves,
            rom,
            _open: open,
        }
    }

    /// What `GameSession::open` does.
    fn start(&self) -> Playing {
        let journal = self.root.path().join("journal");
        let core = Some(self.game.core);
        let mut saves = GameSaves::prepare(&self.saves, &journal, core, &self.rom, None);
        let mut session = CoreSession::load(SessionConfig {
            core_path: &library(self.game.core),
            rom_path: &self.rom,
            system_dir: self.root.path(),
            save_dir: &self.saves,
            rom_data: None,
            staging_dir: None,
            core_options: &[],
            hw_render: None,
            keep_library_loaded: false,
            stage_content: false,
            rumble: true,
        })
        .unwrap();
        assert!(session.save_ram_mut().is_none() && session.rtc_mut().is_none());
        assert!(GameSaves::core_has_files(core));
        saves.core_loaded_its_files(core_files(&mut session));
        assert!(saves.writes_core_files());
        let slots = StateSlots::open(
            self.game.core.id,
            &self.saves,
            self.root.path().join("states"),
            &self.rom,
            self.game.core.display_name,
            saves.writes_core_files(),
        )
        .unwrap();
        Playing {
            session,
            saves,
            slots,
        }
    }

    fn card(&self) -> Option<Vec<u8>> {
        fs::read(self.saves.join(self.game.card)).ok()
    }

    fn continue_warnings(&self) -> Vec<ResumeWarning> {
        let rule = StateLoadRule {
            visible_save_file: self.game.core.visible_save_file_on(self.game.system),
            ..StateLoadRule::for_core(self.game.core, None, None)
        };
        let point = read_resume_point(&self.saves, None, &rule);
        point.expect("a resume point").warnings
    }
}

impl Playing {
    fn run(&mut self, frames: u32) {
        for _ in 0..frames {
            self.session
                .run_frame(
                    &mut NullVideoSink::default(),
                    &mut NullAudioSink::default(),
                    &mut NullInputSource,
                )
                .unwrap();
        }
    }

    /// What `GameSession::flush` does.
    fn flush(&mut self) {
        let files = core_files(&mut self.session);
        self.saves.flush(None, None, files).unwrap();
    }
}

/// The app may be killed right after a flush. A loaded state changes the card, which stands for
/// a game that saves.
fn every_flush_writes_the_card(game: Game) {
    let Some(_lock) = ready(&[library(game.core)]) else {
        return;
    };
    let phone = Phone::new(game);
    let mut playing = phone.start();
    playing.run(5);
    playing.flush();
    assert_eq!(phone.card(), None, "nothing saved yet");
    let mut first = playing.session.save_file().unwrap().to_vec();
    drop(playing);

    let last = first.len() - 1;
    first[last] = 1;
    fs::write(phone.saves.join(phone.game.card), &first).unwrap();
    let mut playing = phone.start();
    playing.run(5);
    playing
        .slots
        .save(RESUME_POINT, &mut playing.session)
        .unwrap();
    drop(playing);
    assert_eq!(phone.continue_warnings(), []);

    let mut second = first.clone();
    second[last] = 2;
    fs::write(phone.saves.join(phone.game.card), &second).unwrap();
    assert_eq!(phone.continue_warnings(), [ResumeWarning::SramNewer]);
    let mut playing = phone.start();
    playing
        .slots
        .load(RESUME_POINT, &mut playing.session)
        .unwrap();
    playing.flush();
    assert_eq!(phone.card(), Some(first), "before the core did");
}

#[test]
fn mobile_gamecube_every_flush_writes_the_card() {
    every_flush_writes_the_card(GAMECUBE);
}

#[test]
fn mobile_ps2_every_flush_writes_the_card() {
    every_flush_writes_the_card(PS2_GAME);
}

/// The same for a game whose saves are a file of any size. It gets them from Dolphin's files.
#[test]
fn mobile_wii_every_flush_writes_the_saves() {
    let Some(_lock) = ready(&[library(WII_GAME.core)]) else {
        return;
    };
    let with_save = |save: &[u8]| {
        let phone = Phone::new(WII_GAME);
        // The core gives programs without a title of their own the letters "NOST".
        let dolphin = phone.saves.join("User/Wii/title/00010001/4e4f5354/data");
        fs::create_dir_all(&dolphin).unwrap();
        fs::write(dolphin.join("game.sav"), save).unwrap();
        phone
    };
    let other = with_save(&[2; 300]);
    drop(other.start());
    let newer = other.card().expect("written at the end");

    let phone = with_save(&[1; 100]);
    let mut playing = phone.start();
    playing.run(5);
    playing
        .slots
        .save(RESUME_POINT, &mut playing.session)
        .unwrap();
    drop(playing);
    let first = phone.card().expect("written at the end");
    assert_eq!(phone.continue_warnings(), []);
    assert!(first.len() < newer.len());

    fs::write(phone.saves.join(phone.game.card), &newer).unwrap();
    assert_eq!(phone.continue_warnings(), [ResumeWarning::SramNewer]);
    let mut playing = phone.start();
    playing
        .slots
        .load(RESUME_POINT, &mut playing.session)
        .unwrap();
    playing.flush();
    assert_eq!(phone.card(), Some(first), "before the core did");
}

/// Two accounts on one phone share the folder of a game.
#[test]
fn mobile_own_card_belongs_to_the_account() {
    for game in [GAMECUBE, WII_GAME, PS2_GAME] {
        card_belongs_to_the_account(game);
    }
}

fn card_belongs_to_the_account(game: Game) {
    let phone = Phone::new(game);
    let journal = phone.root.path().join("journal");
    fs::write(phone.saves.join(phone.game.card), [1]).unwrap();
    let first = SavePair::capture(&phone.saves).unwrap();
    fs::remove_file(phone.saves.join(phone.game.card)).unwrap();
    let second = SavePair::capture(&phone.saves).unwrap();
    first.restore(&phone.saves, &journal).unwrap();
    assert_eq!(phone.card(), Some(vec![1]));
    second.restore(&phone.saves, &journal).unwrap();
    assert_eq!(phone.card(), None);
}

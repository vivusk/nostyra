//! Our GameCube core with the parts a phone session is made of: the memory card, which the core
//! writes by itself and states hold. Skipped, with a note, when the core was not built
//! (`NOSTYRA_REQUIRE_OWN_CORES=1`: it fails). Needs a graphics card.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::fs::{self, File};
use std::path::PathBuf;

use ipc_protocol::OWN_GAMECUBE_CARD_FILE_NAME as CARD;
use libretro_host::{CoreSession, NullAudioSink, NullInputSource, NullVideoSink, SessionConfig};
use system_catalog::NOSTYRA_GAMECUBE;
use tempfile::TempDir;

use crate::commands::resume_point::{read_resume_point, ResumeWarning};
use crate::commands::state_load_rule::StateLoadRule;
use crate::mobile_game_saves::{core_files, GameSaves};
use crate::mobile_psx_core_tests::{library, ready, repo};
use crate::mobile_save_pair::SavePair;
use crate::mobile_state_slots::StateSlots;

const RESUME_POINT: i32 = -1;

struct Phone {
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
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let saves = root.path().join("saves");
        fs::create_dir_all(&saves).unwrap();
        let rom = root.path().join("content.dol");
        let open = File::open(repo("test-assets/roms/nostyra-test.dol")).unwrap();
        content_file_source::link_to_descriptor(&open, &rom).unwrap();
        Self {
            root,
            saves,
            rom,
            _open: open,
        }
    }

    /// What `GameSession::open` does.
    fn start(&self) -> Playing {
        let journal = self.root.path().join("journal");
        let core = Some(&NOSTYRA_GAMECUBE);
        let mut saves = GameSaves::prepare(&self.saves, &journal, core, &self.rom, None);
        let mut session = CoreSession::load(SessionConfig {
            core_path: &library(&NOSTYRA_GAMECUBE),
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
            NOSTYRA_GAMECUBE.id,
            &self.saves,
            self.root.path().join("states"),
            &self.rom,
            "Nostyra GameCube",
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
        fs::read(self.saves.join(CARD)).ok()
    }

    fn continue_warnings(&self) -> Vec<ResumeWarning> {
        let rule = StateLoadRule::for_core(&NOSTYRA_GAMECUBE, None, None);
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
#[test]
fn mobile_gamecube_every_flush_writes_the_card() {
    let Some(_lock) = ready(&[library(&NOSTYRA_GAMECUBE)]) else {
        return;
    };
    let phone = Phone::new();
    let mut playing = phone.start();
    playing.run(5);
    playing.flush();
    assert_eq!(phone.card(), None, "nothing saved yet");
    let mut first = playing.session.save_file().unwrap().to_vec();
    drop(playing);

    let last = first.len() - 1;
    first[last] = 1;
    fs::write(phone.saves.join(CARD), &first).unwrap();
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
    fs::write(phone.saves.join(CARD), &second).unwrap();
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
fn mobile_gamecube_card_belongs_to_the_account() {
    let phone = Phone::new();
    let journal = phone.root.path().join("journal");
    fs::write(phone.saves.join(CARD), [1]).unwrap();
    let first = SavePair::capture(&phone.saves).unwrap();
    fs::remove_file(phone.saves.join(CARD)).unwrap();
    let second = SavePair::capture(&phone.saves).unwrap();
    first.restore(&phone.saves, &journal).unwrap();
    assert_eq!(phone.card(), Some(vec![1]));
    second.restore(&phone.saves, &journal).unwrap();
    assert_eq!(phone.card(), None);
}

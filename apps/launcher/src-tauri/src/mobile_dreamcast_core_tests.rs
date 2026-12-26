//! Our Dreamcast core with the parts a phone session is made of: the memory cards of all four
//! controllers, which the core writes by itself. Skipped, with a note, when the core was not
//! built (`NOSTYRA_REQUIRE_OWN_CORES=1`: it fails).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::fs;
use std::path::PathBuf;

use ipc_protocol::CARD_FILE_ENDINGS;
use libretro_host::{CoreSession, NullAudioSink, NullInputSource, NullVideoSink, SessionConfig};
use system_catalog::NOSTYRA_DREAMCAST;
use tempfile::TempDir;

use crate::commands::resume_point::{read_resume_point, ResumeWarning};
use crate::commands::state_load_rule::StateLoadRule;
use crate::mobile_game_saves::{core_files, CoreFiles, GameSaves};
use crate::mobile_psx_core_tests::{library, ready, repo};
use crate::mobile_save_pair::SavePair;
use crate::mobile_state_slots::StateSlots;

const CARD_BYTES: usize = 128 * 1024;
const RESUME_POINT: i32 = -1;

struct Phone {
    root: TempDir,
    saves: PathBuf,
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
        Self { root, saves }
    }

    fn cards(&self) -> [PathBuf; 4] {
        CARD_FILE_ENDINGS.map(|end| self.saves.join(format!("NSTY-00001{end}")))
    }

    /// The first byte of each card on disk.
    fn numbers(&self) -> [Option<u8>; 4] {
        self.cards()
            .map(|card| fs::read(card).ok().map(|card| card[0]))
    }

    fn write(&self, numbers: [u8; 4]) {
        for (card, number) in self.cards().iter().zip(numbers) {
            fs::write(card, vec![number; CARD_BYTES]).unwrap();
        }
    }

    /// What `GameSession::open` does.
    fn start(&self) -> Playing {
        let rom = repo("test-assets/roms/nostyra-test-dc.gdi");
        let journal = self.root.path().join("journal");
        let core = Some(&NOSTYRA_DREAMCAST);
        let mut saves = GameSaves::prepare(&self.saves, &journal, core, &rom, None);
        let mut session = CoreSession::load(SessionConfig {
            core_path: &library(&NOSTYRA_DREAMCAST),
            rom_path: &rom,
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
        let slots = StateSlots::open(
            NOSTYRA_DREAMCAST.id,
            &self.saves,
            self.root.path().join("states"),
            &rom,
            "Nostyra Dreamcast",
            saves.writes_core_files(),
        )
        .unwrap();
        Playing {
            session,
            saves,
            slots,
        }
    }

    fn continue_warnings(&self) -> Vec<ResumeWarning> {
        let rule = StateLoadRule::for_core(&NOSTYRA_DREAMCAST, None, None);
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

/// The app may be killed right after a flush. A loaded state changes all cards at once, which
/// stands for a game that saves.
#[test]
fn mobile_dreamcast_every_flush_writes_all_four_cards() {
    let Some(_lock) = ready(&[library(&NOSTYRA_DREAMCAST)]) else {
        return;
    };
    let phone = Phone::new();
    let mut playing = phone.start();
    playing.run(5);
    playing.flush();
    assert_eq!(phone.numbers(), [None; 4], "nothing saved yet");
    drop(playing);

    phone.write([1, 2, 3, 4]);
    let mut playing = phone.start();
    playing.run(5);
    playing
        .slots
        .save(RESUME_POINT, &mut playing.session)
        .unwrap();
    drop(playing);
    assert_eq!(phone.continue_warnings(), []);

    phone.write([1, 2, 3, 9]);
    assert_eq!(phone.continue_warnings(), [ResumeWarning::SramNewer]);
    let mut playing = phone.start();
    playing
        .slots
        .load(RESUME_POINT, &mut playing.session)
        .unwrap();
    playing.flush();
    assert_eq!(
        phone.numbers(),
        [1, 2, 3, 4].map(Some),
        "before the core did"
    );
}

#[test]
fn mobile_dreamcast_card_that_cannot_be_read_stays_as_it_is() {
    let Some(_lock) = ready(&[library(&NOSTYRA_DREAMCAST)]) else {
        return;
    };
    let phone = Phone::new();
    phone.write([1, 2, 3, 4]);
    let damaged = &phone.cards()[1];
    fs::write(damaged, b"damaged").unwrap();
    let mut playing = phone.start();
    let messages = playing.session.take_core_messages().join("\n");
    let text = "NSTY-00001.B1.bin cannot be read";
    assert!(messages.contains(text), "{messages}");
    let mut files = core_files(&mut playing.session);
    assert_eq!(files.len(), 3);
    files.insert("NSTY-00001.B1.bin".into(), vec![7; CARD_BYTES]);
    playing.saves.flush(None, None, files).unwrap();
    drop(playing);
    assert_eq!(fs::read(damaged).unwrap(), b"damaged");
}

/// Two accounts on one phone share the folder of a game.
#[test]
fn mobile_dreamcast_cards_belong_to_the_account() {
    let phone = Phone::new();
    let journal = phone.root.path().join("journal");
    phone.write([1, 2, 3, 4]);
    let first = SavePair::capture(&phone.saves).unwrap();
    for card in &phone.cards()[1..] {
        fs::remove_file(card).unwrap();
    }
    fs::write(&phone.cards()[0], [8]).unwrap();
    let second = SavePair::capture(&phone.saves).unwrap();
    first.restore(&phone.saves, &journal).unwrap();
    assert_eq!(phone.numbers(), [1, 2, 3, 4].map(Some));
    second.restore(&phone.saves, &journal).unwrap();
    assert_eq!(phone.numbers(), [Some(8), None, None, None]);
}

/// Only names of memory cards may be written, whatever a core says.
#[test]
fn mobile_files_of_a_core_need_a_known_name() {
    let phone = Phone::new();
    let journal = phone.root.path().join("journal");
    let core = Some(&NOSTYRA_DREAMCAST);
    let rom = phone.root.path().join("content.gdi");
    let mut saves = GameSaves::prepare(&phone.saves, &journal, core, &rom, None);
    let file = |name: &str, byte| CoreFiles::from([(name.to_owned(), vec![byte; 4])]);
    for name in ["../X.A1.bin", "slot1.state", "save.srm"] {
        saves.core_loaded_its_files(file(name, 0));
        assert!(!saves.writes_core_files(), "{name}");
    }
    saves.core_loaded_its_files(file("X.A1.bin", 0));
    saves.flush(None, None, file("X.A1.bin", 1)).unwrap();
    assert_eq!(fs::read(phone.saves.join("X.A1.bin")).unwrap(), [1; 4]);
}

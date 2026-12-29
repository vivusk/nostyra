//! Our PSP core with the parts a phone session is made of: states that are larger than those
//! of the other cores, and the saves on the memory stick, which the core writes by itself.
//! What it says goes to the player. Skipped, with a note, when the core was not built (`NOSTYRA_REQUIRE_OWN_CORES=1`: it fails).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::fs;
#[cfg(unix)]
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Instant;

use libretro_host::{CoreSession, NullAudioSink, NullInputSource, NullVideoSink, SessionConfig};
use system_catalog::NOSTYRA_PSP;
use tempfile::TempDir;

use crate::mobile_core_notices::CoreNotices;
use crate::mobile_game_saves::GameSaves;
use crate::mobile_psx_core_tests::{library, ready, repo};
#[cfg(unix)]
use crate::mobile_staged_game::{GameFiles, StagedGame};
use crate::mobile_state_container::MAX_STATE;
use crate::mobile_state_slots::StateSlots;

const RESUME_POINT: i32 = -1;
/// What the test program saves by itself.
const DATA: &str = "PSP/SAVEDATA/NSTY00001DATA00/DATA.BIN";

struct Phone {
    root: TempDir,
    saves: PathBuf,
}

struct Playing {
    session: CoreSession,
    slots: StateSlots,
}

impl Phone {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let saves = root.path().join("saves");
        fs::create_dir_all(&saves).unwrap();
        Self { root, saves }
    }

    fn start(&self) -> Playing {
        self.play(&repo("test-assets/roms/nostyra-test-psp.iso"))
    }

    /// What `GameSession::open` does.
    fn play(&self, rom: &Path) -> Playing {
        let journal = self.root.path().join("journal");
        let core = Some(&NOSTYRA_PSP);
        let saves = GameSaves::prepare(&self.saves, &journal, core, rom, None);
        let mut session = CoreSession::load(SessionConfig {
            core_path: &library(&NOSTYRA_PSP),
            rom_path: rom,
            system_dir: self.root.path(),
            save_dir: &self.saves,
            rom_data: None,
            staging_dir: None,
            core_options: &[],
            hw_render: None,
            keep_library_loaded: false,
            stage_content: false,
            rumble: false,
        })
        .unwrap();
        assert!(session.save_ram_mut().is_none() && session.rtc_mut().is_none());
        assert!(!GameSaves::core_has_files(core), "the core has its folder");
        let states = self.root.path().join("states");
        let name = session.core_info().name.clone();
        let in_use = saves.writes_core_files();
        let slots =
            StateSlots::open(NOSTYRA_PSP.id, &self.saves, states, rom, &name, in_use).unwrap();
        Playing { session, slots }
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

    fn save(&mut self) -> Result<(), String> {
        self.slots.save(RESUME_POINT, &mut self.session)
    }

    fn load(&mut self) -> Result<(), String> {
        self.slots.load(RESUME_POINT, &mut self.session)
    }

    fn allow_states_of(&mut self, bytes: usize) {
        match &mut self.slots {
            StateSlots::Shared { max_bytes, .. } => *max_bytes = bytes,
            StateSlots::Legacy { .. } => panic!("our cores share their states"),
        }
    }
}

#[test]
fn mobile_psp_saves_on_the_stick_and_continues_a_large_state() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSP)]) else {
        return;
    };
    let phone = Phone::new();
    let mut playing = phone.start();
    playing.run(60);
    assert!(phone.saves.join(DATA).is_file(), "before the app is closed");
    playing.save().unwrap();
    // The limit is about the state itself; its file is packed.
    let bytes = playing.session.serialize().unwrap().len();
    assert!(bytes > MAX_STATE, "{bytes}");
    drop(playing);

    let mut playing = phone.start();
    playing.load().unwrap();
    playing.run(2);
    // The limit is the one of the core, for both ways.
    playing.allow_states_of(bytes - 1);
    assert!(playing.save().unwrap_err().contains("too large"));
    assert!(playing.load().is_err());
    playing.allow_states_of(bytes);
    playing.load().unwrap();
    playing.save().unwrap();
}

/// Says of the save in `sfo`, a `PARAM.SFO`, that it is encrypted, as those of a console are.
fn encrypt(sfo: &mut [u8]) {
    let word = |at: usize| u32::from_le_bytes(sfo[at..at + 4].try_into().unwrap()) as usize;
    let (keys, values, entries) = (word(8), word(12), word(16));
    let is_wanted = |entry: &usize| {
        let key = keys + (word(*entry) & 0xFFFF);
        sfo[key..].starts_with(b"SAVEDATA_PARAMS\0")
    };
    let entry = (0..entries).map(|i| 20 + 16 * i).find(is_wanted).unwrap();
    let flags = values + word(entry + 12);
    sfo[flags] = 0x41;
}

/// The test program saves at its start.
#[test]
fn mobile_psp_says_that_a_save_is_encrypted_while_the_game_runs() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSP)]) else {
        return;
    };
    let phone = Phone::new();
    let said = || {
        let mut playing = phone.start();
        let mut notices = CoreNotices::default();
        let mut said = Vec::new();
        for _ in 0..60 {
            playing.run(1);
            let messages = playing.session.take_core_messages();
            said.extend(notices.notice(messages, Instant::now()));
        }
        said
    };
    assert_eq!(said(), [""; 0]);
    let path = phone.saves.join(DATA).with_file_name("PARAM.SFO");
    let mut sfo = fs::read(&path).unwrap();
    encrypt(&mut sfo);
    fs::write(&path, &sfo).unwrap();
    let said = said();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("This save is encrypted"), "{said:?}");
    assert_eq!(fs::read(&path).unwrap(), sfo, "it stays");
}

/// A file of a picked folder that can be opened, but has no path for the core.
#[cfg(unix)]
struct Opened(PathBuf);

#[cfg(unix)]
impl GameFiles for Opened {
    fn copy(&self, uri: &str, _limit: u64) -> Result<PathBuf, String> {
        Err(format!("{uri} is copied"))
    }

    fn open(&self, uri: &str) -> Option<(File, PathBuf)> {
        Some((File::open(repo(uri)).unwrap(), self.0.join("open")))
    }
}

#[cfg(unix)]
#[test]
fn mobile_psp_plays_a_game_where_it_is() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSP)]) else {
        return;
    };
    for name in [
        "nostyra-test-psp.iso",
        "nostyra-test-psp.cso",
        "nostyra-test-psp/EBOOT.PBP",
    ] {
        let phone = Phone::new();
        let (uri, ext) = (format!("test-assets/roms/{name}"), &name[name.len() - 3..]);
        let files = Opened(phone.root.path().to_owned());
        let staged = StagedGame::new(&uri, ext, true, &Default::default(), &files).unwrap();
        assert!(staged.rom.is_symlink());
        let mut playing = phone.play(&staged.rom);
        playing.run(60);
        assert!(phone.saves.join(DATA).is_file(), "{name}");
    }
}

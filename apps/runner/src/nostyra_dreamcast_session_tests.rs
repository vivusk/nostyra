//! Our Dreamcast core through the runner's own classes: the memory cards of all four
//! controllers (files the core writes by itself) with resume points, and discs that cannot be
//! started. One session at a time under `CORE_LOCK`; skipped, with a note, when the core was
//! not built.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{MutexGuard, PoisonError};

use disc_image::test_gd_images::write_gdi;
use ipc_protocol::{StateSidecar, StateSlotId, CARD_FILE_ENDINGS};
use libretro_host::{CoreSession, NullAudioSink, NullInputSource};
use system_catalog::{DREAMCAST, NOSTYRA_DREAMCAST};
use tempfile::TempDir;
use video_renderer::RgbaFrameBuffer;

use crate::game_save_data::{GameSaveData, STATE_LOADED};
use crate::real_core_session_loader::{core_built, how_to_get, load_session_in};
use crate::runner_data_paths::RunnerDataPaths;
use crate::runner_real_core_suite::{repo, scratch, CORE_LOCK};

const CARD_BYTES: usize = 128 * 1024;

/// The core for this test alone, if it was built.
fn core_for_test() -> Option<MutexGuard<'static, ()>> {
    let lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(NOSTYRA_DREAMCAST.id) {
        eprintln!("skipped: {}", how_to_get(NOSTYRA_DREAMCAST.id));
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
        let data = scratch("nostyra-dreamcast");
        Self { data, rom }
    }

    fn test_disc() -> Self {
        Self::new(repo("test-assets/roms/nostyra-test-dc.gdi"))
    }

    fn paths(&self) -> RunnerDataPaths {
        let game = (&DREAMCAST, &NOSTYRA_DREAMCAST);
        RunnerDataPaths::resolve(Some(self.data.path()), &self.rom, game, Some("ab12")).unwrap()
    }

    fn cards(&self) -> [PathBuf; 4] {
        CARD_FILE_ENDINGS.map(|end| self.paths().saves_dir.join(format!("NSTY-00001{end}")))
    }

    fn start(&self) -> Playing {
        let paths = self.paths();
        let dirs = (paths.system_dir.as_path(), paths.saves_dir.as_path());
        let mut session = load_session_in(NOSTYRA_DREAMCAST.id, &self.rom, dirs, &[], None);
        let saves = GameSaveData::load(&paths, &mut session, 0);
        Playing { session, saves }
    }

    /// What the resume point says of the cards.
    fn recorded(&self) -> BTreeMap<String, u32> {
        let file = self.paths().states_dir.join("nostyra-auto.json");
        let sidecar: StateSidecar = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!((sidecar.sram_crc32, sidecar.save_file_crc32), (None, None));
        sidecar.card_files_crc32
    }

    /// The same of the files, as the launcher reads them.
    fn on_disk(&self) -> BTreeMap<String, u32> {
        let files = self.cards().into_iter().filter(|card| card.exists());
        files
            .map(|card| {
                let name = card.file_name().unwrap().to_str().unwrap().to_owned();
                (name, crc32fast::hash(&std::fs::read(card).unwrap()))
            })
            .collect()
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

    /// The first byte of each card as the game sees it.
    fn numbers(&mut self) -> Vec<u8> {
        let files = self.session.own_save_files();
        files.iter().map(|(_, card)| card[0]).collect()
    }

    fn save_resume_point(&mut self) {
        let frame = RgbaFrameBuffer::default();
        self.saves
            .save_slot(&mut self.session, StateSlotId::Auto, &frame, None)
            .unwrap();
    }

    /// As at the end of a session: the runner's last flush, then the core closes.
    fn quit(mut self) {
        self.saves.flush(&mut self.session);
    }
}

/// Cards as another core, or a session without a resume point, leaves them. This number is
/// in every byte.
fn write_cards(game: &Game, numbers: [u8; 4]) {
    for (card, number) in game.cards().into_iter().zip(numbers) {
        std::fs::write(card, vec![number; CARD_BYTES]).unwrap();
    }
}

#[test]
fn a_resume_point_knows_the_cards_of_all_four_controllers() {
    let Some(_lock) = core_for_test() else { return };
    let game = Game::test_disc();
    write_cards(&game, [1, 2, 3, 4]);
    let mut playing = game.start();
    playing.run(30);
    assert_eq!(playing.numbers(), [1, 2, 3, 4]);
    playing.save_resume_point();
    playing.quit();
    assert_eq!(game.recorded().len(), 4);
    assert_eq!(game.recorded(), game.on_disk(), "nothing to warn of");

    // Another session without a resume point at its end: two cards are newer.
    write_cards(&game, [1, 9, 3, 8]);
    let differ = |(name, crc): (&String, &u32)| game.on_disk()[name] != *crc;
    let changed: Vec<bool> = game.recorded().iter().map(differ).collect();
    assert_eq!(changed, [false, true, false, true]);

    // What the warning is about: Continue goes back to all four cards.
    let mut playing = game.start();
    assert_eq!(playing.numbers(), [1, 9, 3, 8]);
    let (session, id) = (&mut playing.session, StateSlotId::Auto);
    playing.saves.load_slot(session, id).unwrap();
    assert_eq!(playing.numbers(), [1, 2, 3, 4]);
    playing.run(150);
    assert_eq!(game.recorded(), game.on_disk(), "written while it runs");
    playing.quit();
    assert_eq!(game.recorded(), game.on_disk());
}

/// The core plays without a card that it cannot read and leaves the file as it is. A CRC of its
/// memory would never match that file, and every Continue would warn.
#[test]
fn a_resume_point_leaves_out_a_card_that_cannot_be_read() {
    let Some(_lock) = core_for_test() else { return };
    let game = Game::test_disc();
    write_cards(&game, [1, 2, 3, 4]);
    let [_, damaged, ..] = game.cards();
    std::fs::write(&damaged, b"damaged").unwrap();
    let mut playing = game.start();
    playing.run(90);
    playing.save_resume_point();
    playing.quit();
    let recorded = game.recorded();
    let names: Vec<&str> = recorded.keys().map(String::as_str).collect();
    let expected = [
        "NSTY-00001.A1.bin",
        "NSTY-00001.C1.bin",
        "NSTY-00001.D1.bin",
    ];
    assert_eq!(names, expected);
    assert_eq!(std::fs::read(damaged).unwrap(), b"damaged");
}

fn has_a_picture(frame: &RgbaFrameBuffer) -> bool {
    let pixels = frame.pixels().as_chunks::<4>().0;
    pixels.iter().any(|pixel| pixel[..3] != [0; 3])
}

/// The disc menu after a choice that does not play: the player reads why and takes another one.
#[test]
fn a_disc_that_cannot_be_started_is_named_and_another_one_plays() {
    let Some(_lock) = core_for_test() else { return };
    let mut game = Game::new(PathBuf::new());
    let folder = game.data.path().to_owned();
    // It has a head and no files.
    let bad = write_gdi(&folder, "bad", "NSTY-00001", false);
    let mut track = std::fs::read(folder.join("bad-track03.bin")).unwrap();
    track.resize(200 * 2352, 0);
    std::fs::write(folder.join("bad-track03.bin"), track).unwrap();
    let good = repo("test-assets/roms/nostyra-test-dc.gdi");
    let good = std::fs::canonicalize(good).unwrap();
    game.rom = folder.join("two.m3u");
    std::fs::write(
        &game.rom,
        format!("{}\n{}\n", good.display(), bad.display()),
    )
    .unwrap();

    let mut playing = game.start();
    assert!(has_a_picture(&playing.run(30)));
    assert!(playing.session.take_core_messages().is_empty());
    let discs = playing.session.discs().unwrap();
    assert_eq!(discs.count(), 2);
    discs.swap_to(1).unwrap();
    // "Reset game" starts from the disc in the drive.
    playing.session.reset();
    playing.run(60);
    let messages = playing.session.take_core_messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].starts_with("This disc cannot be started: "));

    playing.session.discs().unwrap().swap_to(0).unwrap();
    assert!(has_a_picture(&playing.run(90)));
    assert!(playing.session.take_core_messages().is_empty());
    playing.save_resume_point();
    let (status, _) = {
        playing.saves.select_slot(0);
        playing
            .saves
            .save_state(&mut playing.session, &RgbaFrameBuffer::default(), None);
        playing.saves.load_state(&mut playing.session)
    };
    assert_eq!(status, STATE_LOADED);
    playing.quit();
}

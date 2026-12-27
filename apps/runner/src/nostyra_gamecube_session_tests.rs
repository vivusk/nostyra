//! Our GameCube core through the runner's own classes: the program that Dolphin's suite runs
//! too, and the memory card in resume points and beside Dolphin's saves. One session at a time
//! under `CORE_LOCK`; skipped, with a note, when the core was not built. Needs a graphics card.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use ipc_protocol::{
    StateSidecar, StateSlotId, OWN_GAMECUBE_CARD_FILE_NAME, OWN_WII_SAVES_FILE_NAME,
};
use libretro_host::{CoreSession, NullAudioSink, NullInputSource};
use system_catalog::{GC, NOSTYRA_GAMECUBE, WII};
use video_renderer::RgbaFrameBuffer;

use crate::dreamcast_real_core_checks_tests::pixel;
use crate::game_save_data::GameSaveData;
use crate::psp_real_core_suite_tests::gamecube_checks::{
    boot, check_audio, check_field_counter, run, GC_DOL,
};
use crate::real_core_session_loader::{core_built, how_to_get, load_session_in};
use crate::runner_data_paths::RunnerDataPaths;
use crate::runner_held_input::HeldInput;
use crate::runner_real_core_suite::{repo, scratch, CORE_LOCK};

const BLOCK: usize = 0x2000;

/// White, then the block that changes with every field, then the one that A turns green.
pub(crate) fn check_program(session: &mut CoreSession) {
    boot(session);
    check_field_counter(session);
    check_audio(session);
    let blocks: Vec<_> = (0..2)
        .map(|_| pixel(&run(session, HeldInput::None, 1).0.last, 0.1, 0.133))
        .collect();
    assert!(blocks.iter().all(|block| block[2] > 200), "{blocks:?}");
    assert_ne!(blocks[0][0] > 200, blocks[1][0] > 200, "{blocks:?}");
    let pad = |session: &mut CoreSession, held| {
        let picture = run(session, held, 6).0.last;
        assert_eq!(picture.size(), (640, 480));
        assert!(pixel(&picture, 0.0625, 0.8).iter().all(|&part| part > 200));
        pixel(&picture, 0.25, 0.133)
    };
    for (held, main) in [
        (HeldInput::None, 0),
        (HeldInput::Joypad(8), 1),
        (HeldInput::None, 0),
    ] {
        let block = pad(session, held);
        assert!(block[main] > 200 && block[1 - main] < 100, "{block:?}");
    }
}

/// One save as Dolphin keeps it: the entry of the card's list, and a block.
fn gci(byte: u8) -> Vec<u8> {
    let mut file = vec![byte; 0x40 + BLOCK];
    file[..8].copy_from_slice(b"NSTY01\xFF\0");
    file[8..0x38].fill(0);
    file[8..12].copy_from_slice(b"save");
    file[0x38..0x3A].copy_from_slice(&[0, 1]);
    file
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn play(session: &mut CoreSession, saves: &mut GameSaveData, frames: usize) {
    for _ in 0..frames {
        let mut frame = RgbaFrameBuffer::default();
        session
            .run_frame(
                &mut frame,
                &mut NullAudioSink::default(),
                &mut NullInputSource,
            )
            .unwrap();
        saves.tick(session);
    }
}

#[test]
fn a_new_gamecube_card_takes_dolphins_saves_and_resume_points_know_it() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(NOSTYRA_GAMECUBE.id) {
        eprintln!("skipped: {}", how_to_get(NOSTYRA_GAMECUBE.id));
        return;
    }
    let (data, rom): (_, PathBuf) = (scratch("nostyra-gamecube"), repo(GC_DOL));
    let game = (&GC, &NOSTYRA_GAMECUBE);
    let paths = RunnerDataPaths::resolve(Some(data.path()), &rom, game, Some("ab12")).unwrap();
    let dirs = (paths.system_dir.as_path(), paths.saves_dir.as_path());
    let dolphin = paths.saves_dir.join("User/GC/USA/Card A/01-NSTY-save.gci");
    std::fs::create_dir_all(dolphin.parent().unwrap()).unwrap();
    std::fs::write(&dolphin, gci(7)).unwrap();

    let mut session = load_session_in(NOSTYRA_GAMECUBE.id, &rom, dirs, &[], None);
    assert_eq!(
        session.take_core_messages(),
        ["Saves copied from Dolphin: 1"]
    );
    let mut saves = GameSaveData::load(&paths, &mut session, 0);
    play(&mut session, &mut saves, 10);
    let card = session.save_file().unwrap().to_vec();
    assert_eq!(card[5 * BLOCK..6 * BLOCK], [7; BLOCK]);
    let frame = RgbaFrameBuffer::default();
    saves
        .save_slot(&mut session, StateSlotId::Auto, &frame, None)
        .unwrap();
    let sidecar = read(&paths.states_dir.join("nostyra-auto.json"));
    let sidecar: StateSidecar = serde_json::from_slice(&sidecar).unwrap();
    assert_eq!(sidecar.save_file_crc32, Some(crc32fast::hash(&card)));
    saves.flush(&mut session);
    drop(session);
    // Dolphin's file is as it was, and what makes the next start smoother is in a folder that
    // no sync and no backup takes.
    assert_eq!(read(&dolphin), gci(7));
    let cache = paths
        .saves_dir
        .join("User/Cache/nostyra-gamecube.pipelines");
    assert!(cache.exists());

    // There is a card now, with something newer on it: Dolphin's saves stay where they are,
    // and Continue goes back to the time of the resume point.
    let mut newer = card.clone();
    newer[5 * BLOCK] = 9;
    let file = paths.saves_dir.join(OWN_GAMECUBE_CARD_FILE_NAME);
    std::fs::write(&file, &newer).unwrap();
    let mut session = load_session_in(NOSTYRA_GAMECUBE.id, &rom, dirs, &[], None);
    assert!(session.take_core_messages().is_empty());
    assert_eq!(session.save_file().unwrap(), newer);
    let mut saves = GameSaveData::load(&paths, &mut session, 0);
    saves.load_slot(&mut session, StateSlotId::Auto).unwrap();
    assert_eq!(session.save_file().unwrap(), card);
    play(&mut session, &mut saves, 150);
    assert_eq!(read(&file), card, "written while it runs");
}

/// The Wii's half: the program that Dolphin's suite runs too, with a controller of the
/// GameCube, as it wants it; and the saves, handled like the card above.
#[test]
fn a_wii_program_plays_and_its_resume_points_know_the_saves() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(NOSTYRA_GAMECUBE.id) {
        eprintln!("skipped: {}", how_to_get(NOSTYRA_GAMECUBE.id));
        return;
    }
    let rom = repo("test-assets/roms/nostyra-test-wii.dol");
    let data = scratch("nostyra-wii");
    let game = (&WII, &NOSTYRA_GAMECUBE);
    let paths = RunnerDataPaths::resolve(Some(data.path()), &rom, game, Some("ab12")).unwrap();
    let dirs = (paths.system_dir.as_path(), paths.saves_dir.as_path());
    // The core gives programs without a title of their own the letters "NOST".
    let dolphin = paths
        .saves_dir
        .join("User/Wii/title/00010001/4e4f5354/data/game.sav");
    std::fs::create_dir_all(dolphin.parent().unwrap()).unwrap();
    std::fs::write(&dolphin, [7; 100]).unwrap();

    let grip = [(
        "nostyra_gamecube_wii_controls".to_owned(),
        "GameCube controller".to_owned(),
    )];
    let mut session = load_session_in(NOSTYRA_GAMECUBE.id, &rom, dirs, &grip, None);
    assert_eq!(
        session.take_core_messages(),
        ["Saves copied from Dolphin: 1"]
    );
    let mut saves = GameSaveData::load(&paths, &mut session, 0);
    check_program(&mut session);
    let kept = session.save_file().unwrap().to_vec();
    let slot = |saves: &mut GameSaveData, session: &mut CoreSession| {
        let frame = RgbaFrameBuffer::default();
        saves
            .save_slot(session, StateSlotId::Auto, &frame, None)
            .unwrap();
        let sidecar = read(&paths.states_dir.join("nostyra-auto.json"));
        serde_json::from_slice::<StateSidecar>(&sidecar).unwrap()
    };
    let sidecar = slot(&mut saves, &mut session);
    assert_eq!(sidecar.save_file_crc32, Some(crc32fast::hash(&kept)));
    drop(session);
    let file = paths.saves_dir.join(OWN_WII_SAVES_FILE_NAME);
    assert_eq!(read(&file), kept, "what the resume point says");
    assert_eq!(read(&dolphin), [7; 100]);

    // A damaged file stays, and is no measure for a resume point.
    std::fs::write(&file, [1, 2, 3]).unwrap();
    let mut session = load_session_in(NOSTYRA_GAMECUBE.id, &rom, dirs, &grip, None);
    let messages = session.take_core_messages();
    assert!(messages[0].contains("cannot be read"), "{messages:?}");
    let mut saves = GameSaveData::load(&paths, &mut session, 0);
    play(&mut session, &mut saves, 10);
    assert_eq!(slot(&mut saves, &mut session).save_file_crc32, None);
    drop(session);
    assert_eq!(read(&file), [1, 2, 3]);
}

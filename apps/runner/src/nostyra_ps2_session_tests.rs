//! Our PlayStation 2 core through the runner's own classes: the memory card in resume points
//! and beside the game's states, and that it starts without a BIOS file. One session at a time
//! under `CORE_LOCK`; skipped, with a note, when the core was not built. Needs a graphics card.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::sync::PoisonError;

use ipc_protocol::{StateSidecar, StateSlotId, OWN_PS2_CARD_FILE_NAME};
use libretro_host::{CoreSession, NullAudioSink, NullInputSource};
use system_catalog::{NOSTYRA_PS2, PS2};
use video_renderer::RgbaFrameBuffer;

use crate::game_save_data::GameSaveData;
use crate::real_core_session_loader::{core_built, core_path, how_to_get, load_session_in};
use crate::runner_data_paths::RunnerDataPaths;
use crate::runner_real_core_suite::{repo, scratch, CORE_LOCK};
use crate::runner_session_config::prepare_core;

/// More than the program needs for all calls, and the kit's wait before it writes.
const FIELDS: usize = 900;

fn play(session: &mut CoreSession, saves: &mut GameSaveData, fields: usize) -> RgbaFrameBuffer {
    let mut frame = RgbaFrameBuffer::default();
    for _ in 0..fields {
        session
            .run_frame(
                &mut frame,
                &mut NullAudioSink::default(),
                &mut NullInputSource,
            )
            .unwrap();
        saves.tick(session);
    }
    frame
}

#[test]
fn a_ps2_program_saves_without_a_bios_and_resume_points_know_the_card() {
    let _lock = CORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if !core_built(NOSTYRA_PS2.id) {
        eprintln!("skipped: {}", how_to_get(NOSTYRA_PS2.id));
        return;
    }
    // It writes to the card and reads that again; the picture is green if all of it was right.
    let rom = repo("test-assets/roms/nostyra-test-ps2-cards.elf");
    let data = scratch("nostyra-ps2");
    let game = (&PS2, &NOSTYRA_PS2);
    let paths = RunnerDataPaths::resolve(Some(data.path()), &rom, game, Some("ab12")).unwrap();
    prepare_core(game, &core_path(NOSTYRA_PS2.id), &paths.system_dir, &rom).expect("no BIOS");
    let dirs = (paths.system_dir.as_path(), paths.saves_dir.as_path());
    let mut session = load_session_in(NOSTYRA_PS2.id, &rom, dirs, &[], None);
    let mut saves = GameSaveData::load(&paths, &mut session, 0);
    let empty = session.save_file().unwrap().to_vec();
    let frame = play(&mut session, &mut saves, FIELDS);
    let middle = crate::dreamcast_real_core_checks_tests::pixel(&frame, 0.5, 0.5);
    assert!(middle[1] > 100 && middle[0] < 60, "{middle:?}");
    let card = session.save_file().unwrap().to_vec();
    assert_ne!(card, empty);
    let file = paths.saves_dir.join(OWN_PS2_CARD_FILE_NAME);
    assert!(
        std::fs::read(&file).unwrap() == card,
        "written while it runs"
    );
    saves
        .save_slot(&mut session, StateSlotId::Auto, &frame, None)
        .unwrap();
    let sidecar = std::fs::read(paths.states_dir.join("nostyra-auto.json")).unwrap();
    let sidecar: StateSidecar = serde_json::from_slice(&sidecar).unwrap();
    assert_eq!(sidecar.save_file_crc32, Some(crc32fast::hash(&card)));
    drop(session);

    // Something newer is on the card; Continue goes back to the time of the resume point.
    let mut newer = card.clone();
    *newer.last_mut().unwrap() ^= 1;
    std::fs::write(&file, &newer).unwrap();
    let mut session = load_session_in(NOSTYRA_PS2.id, &rom, dirs, &[], None);
    assert!(session.save_file().unwrap() == newer);
    let saves = GameSaveData::load(&paths, &mut session, 0);
    saves.load_slot(&mut session, StateSlotId::Auto).unwrap();
    assert!(session.save_file().unwrap() == card);
}

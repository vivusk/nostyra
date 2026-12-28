//! Our own cores' state files beside those of the standard core (called from
//! `own_cores_real_core_suite_tests`).

use std::path::{Path, PathBuf};

use ipc_protocol::{
    state_file, state_file_for, StateSidecar, StateSlotId, OWN_CORE_STATE_PREFIX, SIDECAR_FILE_EXT,
    STATE_FILE_EXT, STATE_SLOT_FILE_EXTS,
};
use libretro_host::{CoreSession, NullAudioSink, NullInputSource};
use system_catalog::{CoreSpec, SystemSpec};
use video_renderer::RgbaFrameBuffer;

use crate::game_save_data::{GameSaveData, STATE_LOADED, STATE_SAVED};
use crate::real_core_session_loader::{core_path, load_session};
use crate::runner_core_spec::spec_for;
use crate::runner_data_paths::RunnerDataPaths;
use crate::runner_real_core_suite::scratch;

/// Slot of the standard core that the Nostyra session also uses.
const SHARED: StateSlotId = StateSlotId::Numbered(3);
/// Slot only the standard core has.
const FOREIGN_ONLY: u8 = 5;

/// States another core left in `dir`: slots 0, 3, 5 and the resume point.
pub(super) fn write_foreign_states(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let slots = [
        StateSlotId::Numbered(0),
        SHARED,
        StateSlotId::Numbered(FOREIGN_ONLY),
        StateSlotId::Auto,
    ];
    let mut files = Vec::new();
    for id in slots {
        for ext in STATE_SLOT_FILE_EXTS {
            let path = state_file(dir, id, ext);
            let bytes = format!("{id} {ext} of the standard core").into_bytes();
            std::fs::write(&path, &bytes).unwrap();
            files.push((path, bytes));
        }
    }
    files
}

pub(super) fn assert_untouched(files: &[(PathBuf, Vec<u8>)]) {
    for (path, bytes) in files {
        assert_eq!(&std::fs::read(path).unwrap(), bytes, "{}", path.display());
    }
}

/// The path a launch takes: the spec from the library file, then F1 / F3 and the
/// resume point write and read `nostyra-*` only, and the standard core's slots are
/// neither offered nor changed.
pub(super) fn check_state_files_of_a_launch(
    core: &'static CoreSpec,
    system: &'static SystemSpec,
    rom: &Path,
) {
    let spec = spec_for(system, &core_path(core.id));
    assert_eq!(spec.id, core.id, "rules of the loaded core");
    let data = scratch(&format!("own-states-{}", core.id));
    let paths = RunnerDataPaths::resolve(Some(data.path()), rom, (system, spec), None).unwrap();
    let foreign = write_foreign_states(&paths.states_dir);
    let mut session = load_session(core.id, rom, &paths.saves_dir);
    let mut frame = RgbaFrameBuffer::default();
    for _ in 0..30 {
        session
            .run_frame(
                &mut frame,
                &mut NullAudioSink::default(),
                &mut NullInputSource,
            )
            .unwrap();
    }
    let mut saves = GameSaveData::load(&paths, &mut session, FOREIGN_ONLY);
    assert!(!saves.has_state(StateSlotId::Auto), "not our resume point");
    assert_eq!(saves.saved_at(FOREIGN_ONLY), None);
    assert_eq!(saves.load_state(&mut session).0, "Empty slot");
    saves.select_slot(3);
    assert_eq!(saves.save_state(&mut session, &frame, None), STATE_SAVED);
    assert_eq!(saves.load_state(&mut session).0, STATE_LOADED);
    saves
        .save_slot(&mut session, StateSlotId::Auto, &frame, None)
        .unwrap();
    drop(saves); // joins the thumbnail worker
    for id in [SHARED, StateSlotId::Auto] {
        for ext in STATE_SLOT_FILE_EXTS {
            let own = own_file(&paths, id, ext);
            assert!(own.is_file(), "{}", own.display());
        }
        let sidecar = std::fs::read(own_file(&paths, id, SIDECAR_FILE_EXT)).unwrap();
        let sidecar: StateSidecar = serde_json::from_slice(&sidecar).unwrap();
        assert_eq!(sidecar.core_name, core.id);
    }
    assert_untouched(&foreign);
    check_foreign_state_is_refused(&paths, &mut session);
}

/// Second barrier: a standard core's state renamed to our file name is refused by the
/// core name in its sidecar.
fn check_foreign_state_is_refused(paths: &RunnerDataPaths, session: &mut CoreSession) {
    let id = StateSlotId::Numbered(7);
    let sidecar = StateSidecar {
        core_name: "Other core".into(),
        ..StateSidecar::default()
    };
    let json = serde_json::to_vec(&sidecar).unwrap();
    std::fs::write(own_file(paths, id, SIDECAR_FILE_EXT), json).unwrap();
    std::fs::write(own_file(paths, id, STATE_FILE_EXT), b"other core's state").unwrap();
    let saves = GameSaveData::load(paths, session, 7);
    let error = saves.load_slot(session, id).expect_err("refused");
    assert!(error.to_string().contains("Other core"), "{error:#}");
}

fn own_file(paths: &RunnerDataPaths, id: StateSlotId, ext: &str) -> PathBuf {
    state_file_for(&paths.states_dir, OWN_CORE_STATE_PREFIX, id, ext)
}

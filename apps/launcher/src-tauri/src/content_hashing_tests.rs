use std::path::Path;

use game_library::{scan_library_with_options, ScanOptions};
use storage_db::{list_games, unhashed_games, GameListQuery};

use super::*;
use crate::app_state::{ActiveSession, AppPaths};
use crate::commands::game_data_target::GameDataTarget;
use crate::shared_catalogs::SharedCatalogs;

/// A library with a PSP and a DS game that a scan has listed without reading them.
fn library() -> (tempfile::TempDir, AppState) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_path_buf();
    let roms = root.join("roms");
    std::fs::create_dir_all(&roms).unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test-assets/roms");
    for name in ["nostyra-test-psp.iso", "nostyra-test.nds"] {
        std::fs::copy(assets.join(name), roms.join(name)).unwrap();
    }
    let conn = storage_db::open_in_memory_database().unwrap();
    let folder = storage_db::add_library_folder(&conn, roms.to_str().unwrap(), 1).unwrap();
    let state = AppState {
        db: Mutex::new(conn),
        catalogs: SharedCatalogs::default(),
        paths: AppPaths {
            cores_dir: root.join("cores"),
            artwork_dir: root.join("artwork"),
            data_root: root,
            runner: "nostyra-runner".into(),
        },
        scan_cancel: Mutex::default(),
        scan_rerun: AtomicBool::default(),
        scan_progress: Mutex::default(),
        hashing: ContentHashing::default(),
        http: http_download_util::build_http_client("test", true),
        thumbnail_indexes: Mutex::default(),
        artwork_cancel: Mutex::default(),
        artwork_rerun: AtomicBool::default(),
        artwork_queued_games: Mutex::default(),
        artwork_progress: Mutex::default(),
        core_download: Mutex::default(),
        seen_core_fallbacks: Mutex::default(),
        session: Mutex::default(),
        cloud: crate::cloud_sync_state::CloudSyncState::default(),
    };
    let options = ScanOptions {
        hash_later_above: 0,
        ..ScanOptions::default()
    };
    let none = AtomicBool::default();
    let folders = [folder];
    scan_library_with_options(
        &state.db,
        &folders,
        &state.catalogs.open(),
        1,
        &|_| {},
        &none,
        options,
    )
    .unwrap();
    assert_eq!(waiting(&state).len(), 2);
    (temp, state)
}

fn waiting(state: &AppState) -> Vec<i64> {
    let games = unhashed_games(&state.db()).unwrap();
    games.iter().map(|game| game.id).collect()
}

#[test]
fn a_wanted_game_is_read_and_has_saves_of_its_own() {
    let (_temp, state) = library();
    let [first, second] = waiting(&state)[..] else {
        panic!("two games");
    };
    let shown = GameDataTarget::load(&state, second).unwrap();
    assert_eq!(shown.content_sha1, "");
    let target = GameDataTarget::load_identified(&state, second).unwrap();
    assert_eq!(target.content_sha1.len(), 40);
    let layers = target.config_layers(&state.paths.data_root);
    let id = ipc_protocol::content_id(&target.content_sha1).unwrap();
    assert!(layers.game.to_string_lossy().contains(&id));
    assert_eq!(waiting(&state), [first]);
    assert!(lock(&state.hashing.waited).is_empty());
    assert!(
        ensure_identified(&state, 999).unwrap(),
        "not in the library"
    );
}

#[test]
fn the_background_reads_all_games_but_leaves_out_what_it_cannot_read() {
    let (temp, state) = library();
    std::fs::remove_file(temp.path().join("roms/nostyra-test.nds")).unwrap();
    assert_eq!(read_waiting_games(&state).unwrap(), 1);
    let left = waiting(&state);
    assert_eq!(left.len(), 1);
    let error = ensure_identified(&state, left[0]).unwrap_err();
    assert!(error.message.starts_with("Cannot read the game file"));
    let games = list_games(&state.db(), &GameListQuery::default()).unwrap();
    assert_eq!(games.len(), 2, "it is still listed");
}

#[test]
fn the_background_makes_room() {
    let (_temp, state) = library();
    let [first, second] = waiting(&state)[..] else {
        panic!("two games");
    };
    assert!(may_read(&state, first));
    {
        let _play = state.hashing.wait_for(second);
        assert!(!may_read(&state, first), "another game is waited for");
        assert!(may_read(&state, second), "the very game");
    }
    assert!(may_read(&state, first));
    {
        let _starting = lock(&state.session);
        assert!(!may_read(&state, first));
    }
    *lock(&state.scan_cancel) = Some(Arc::default());
    assert!(!may_read(&state, first));
    *lock(&state.scan_cancel) = None;
    *lock(&state.session) = Some(ActiveSession {
        game_id: 7,
        unit_keys: std::collections::BTreeSet::new(),
        control: None,
    });
    assert!(!may_read(&state, first));
}

#[test]
fn waiting_can_be_cancelled() {
    let (_temp, state) = library();
    let game = waiting(&state)[0];
    // Another game is being read.
    let turn = lock(&state.hashing.turn);
    std::thread::scope(|scope| {
        let waits = scope.spawn(|| ensure_identified(&state, game).unwrap());
        while !state.hashing.wanted(game).0 {
            sleep(Duration::from_millis(1));
        }
        state.hashing.cancel(game);
        assert!(!waits.join().unwrap());
    });
    drop(turn);
    assert_eq!(waiting(&state).len(), 2);
    assert!(ensure_identified(&state, game).unwrap());
}

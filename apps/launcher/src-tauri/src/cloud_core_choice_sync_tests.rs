//! Core choices between simulated devices through the launcher's jobs: sent after a choice,
//! taken along by the library pass, never replaced by what a device falls back to.

use std::path::PathBuf;

use cloud_sync::providers::fake_cloud_provider::{FakeCloudProvider, FakeOp};
use cloud_sync::{SyncScope, SyncStatus, INDEX_PATH};
use config_layers::{read_core_choice, write_core_choice};
use system_catalog::NOSTYRA_SNES;

use super::*;
use crate::cloud_library_pass::{run_pass, PassGame, PassRequest, PassSummary};
use crate::cloud_provider_factory::local_folder;
use crate::cloud_test_harness::{fake_account, TestHost, SHA1_A, SYSTEM};
use crate::commands::core_resolution::chosen_core_in;
use crate::commands::core_resolution::tests::{add_library, scratch};

const PHONE: SyncScope = SyncScope {
    sync_states: true,
    android: true,
    own_core_states: false,
    web_files: false,
    only_small_json: false,
    max_file_bytes: cloud_sync::MAX_SYNC_FILE_BYTES,
};

fn pass_over(
    host: &TestHost,
    account: &CloudAccount,
    scope: SyncScope,
    games: Vec<PassGame>,
) -> PassSummary {
    let request = PassRequest {
        games,
        choice: None,
        only_changed: true,
    };
    run_pass(host, account, scope, request)
}

/// Sync now on a device without games.
fn pass(host: &TestHost, account: &CloudAccount) -> PassSummary {
    pass_over(host, account, SyncScope::default(), Vec::new())
}

fn choose(host: &TestHost, system: &str, core: &str) {
    while_choices_are_idle(&host.ctx(), || {
        write_core_choice(host.root(), system, core).unwrap();
    });
}

fn sent(result: Option<UnitResult>) -> Vec<String> {
    match result {
        Some(UnitResult::Done(outcome)) if outcome.status == SyncStatus::Synced => outcome.pushed,
        other => panic!("{other:?}"),
    }
}

fn change_events(host: &TestHost) -> usize {
    let events = host.0.events.lock().unwrap();
    let changes = events
        .iter()
        .filter(|(name, _)| name == CORE_CHOICES_CHANGED);
    changes.count()
}

fn choice_file(host: &TestHost, system: &str) -> Vec<u8> {
    let dir = host.root().join("config/core-choices");
    std::fs::read(dir.join(format!("{system}.json"))).unwrap()
}

/// Every cloud file of the unit with its content.
fn in_cloud(fake: &FakeCloudProvider) -> Vec<(String, Vec<u8>)> {
    let paths = fake.paths().into_iter();
    let own = paths.filter(|path| path.starts_with("shared/core-choices/"));
    own.map(|path| (path.clone(), fake.get(&path).unwrap()))
        .collect()
}

fn use_local_folder(host: &TestHost, folder: &std::path::Path) {
    let path = config_layers::global_config_path(host.root());
    let text = |value: &str| Some(config_layers::Value::from(value.to_owned()));
    let entries = [
        ("cloud.provider", text("local_folder")),
        ("cloud.local_folder", text(&folder.to_string_lossy())),
    ];
    config_layers::set_layer_values(&path, &entries).unwrap();
}

#[test]
fn a_choice_is_sent_at_once_and_the_next_pass_elsewhere_takes_it() {
    let folder = tempfile::tempdir().unwrap();
    let (a, b) = (TestHost::new("A"), TestHost::new("B"));
    for host in [&a, &b] {
        use_local_folder(host, folder.path());
    }
    choose(&a, "snes", "nostyra_snes");
    assert_eq!(sent(sync_if_signed_in(&a)), ["snes.json"]);
    assert!(sent(sync_if_signed_in(&a)).is_empty(), "sent once");
    assert_eq!(change_events(&a), 0, "nothing new on A");

    let account = local_folder(folder.path());
    assert_eq!(pass(&b, &account).synced_units, 1);
    assert_eq!(choice_file(&b, "snes"), choice_file(&a, "snes"));
    assert_eq!(change_events(&b), 1);
    // Back to the default on B; a phone has the same files.
    choose(&b, "snes", "snes9x");
    assert_eq!(sent(sync_if_signed_in(&b)), ["snes.json"]);
    for host in [&a, &TestHost::new("phone")] {
        let summary = pass_over(host, &account, PHONE, Vec::new());
        assert_eq!((summary.synced_units, summary.pending_units), (1, 0));
        assert_eq!(
            read_core_choice(host.root(), "snes").as_deref(),
            Some("snes9x")
        );
        assert_eq!(change_events(host), 1);
    }
}

#[test]
fn a_core_this_device_lacks_plays_the_default_and_is_never_written_back() {
    for wanted in ["nostyra_snes", "from_a_newer_version"] {
        let fake = Arc::new(FakeCloudProvider::new());
        let account = fake_account(&fake);
        let (a, b) = (TestHost::new("A"), TestHost::new("B"));
        choose(&a, "snes", wanted);
        choose(&a, "no-such-system", wanted);
        sync_core_choices(&a, &account);
        let cloud = in_cloud(&fake);
        pass(&b, &account);
        let no_cores: [PathBuf; 0] = [];
        let plays = || chosen_core_in(b.root(), &no_cores, "snes").unwrap();
        let same = |when: &str| {
            assert_eq!(plays().core.id, "snes9x", "{when}");
            assert_eq!(plays().fallback.unwrap().wanted_id, wanted, "{when}");
            for system in ["snes", "no-such-system"] {
                assert_eq!(choice_file(&b, system), choice_file(&a, system), "{when}");
            }
            assert_eq!(in_cloud(&fake), cloud, "{when}");
        };
        same("first sync");
        pass(&b, &account);
        sync_core_choices(&b, &account);
        same("later syncs");
        // Without a base (lost, or signed in again after a switch) the first sync adopts.
        std::fs::remove_dir_all(b.root().join("cloud/base")).unwrap();
        sync_core_choices(&b, &account);
        same("first sync again");

        // B's own choice for another system leaves these entries alone.
        choose(&b, "gba", "mgba");
        assert_eq!(sent(sync_core_choices(&b, &account)), ["gba.json"]);
        assert_eq!(plays().fallback.unwrap().wanted_id, wanted);
        let blobs = |files: &[(String, Vec<u8>)]| {
            let of_a = files.iter().filter(|(path, _)| !path.ends_with("gba.json"));
            of_a.filter(|(path, _)| path.contains("/blobs/"))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert!(!blobs(&cloud).is_empty());
        assert_eq!(blobs(&in_cloud(&fake)), blobs(&cloud));

        // Conflict: A changes its mind while B has no base. B's copy came from the cloud, so
        // it does not win although its file is newer.
        choose(&a, "snes", "snes9x");
        sync_core_choices(&a, &account);
        std::fs::remove_dir_all(b.root().join("cloud/base")).unwrap();
        sync_core_choices(&b, &account);
        assert_eq!(
            read_core_choice(b.root(), "snes").as_deref(),
            Some("snes9x")
        );
        pass(&a, &account);
        assert_eq!(
            read_core_choice(a.root(), "snes").as_deref(),
            Some("snes9x")
        );
    }
}

#[test]
fn signed_out_or_turned_off_nothing_is_sent() {
    let host = TestHost::new("A");
    choose(&host, "snes", "nostyra_snes");
    assert!(sync_if_signed_in(&host).is_none(), "cloud saves are off");
    let folder = tempfile::tempdir().unwrap();
    use_local_folder(&host, &folder.path().join("gone"));
    assert!(sync_if_signed_in(&host).is_none(), "folder not there");
    assert!(!host.root().join("cloud").exists());
    assert_eq!(
        read_core_choice(host.root(), "snes").as_deref(),
        Some("nostyra_snes")
    );
}

#[test]
fn a_queued_job_checks_that_the_account_is_still_in_use() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let host = TestHost::new("A");
    let key = local_folder(one.path()).account_key;
    let current = || choices_belong_to(&host.ctx(), &key);
    assert!(!current(), "off");
    use_local_folder(&host, one.path());
    assert!(current());
    use_local_folder(&host, two.path());
    assert!(!current(), "another account");
}

#[test]
fn a_pass_costs_nothing_extra_without_a_changed_choice() {
    for scope in [SyncScope::default(), PHONE] {
        let fake = Arc::new(FakeCloudProvider::new());
        let account = fake_account(&fake);
        let host = TestHost::new("A");
        let game = host.game(SYSTEM, SHA1_A);
        host.write(&game, "save.srm", b"save");
        let clean_pass = || {
            let games = vec![PassGame {
                game_id: 1,
                units: host.units(&game),
            }];
            pass_over(&host, &account, scope, games);
            let games = vec![PassGame {
                game_id: 1,
                units: host.units(&game),
            }];
            fake.clear_calls();
            let summary = pass_over(&host, &account, scope, games);
            assert_eq!((summary.synced_units, summary.pending_units), (0, 0));
            assert_eq!(fake.calls(), [(FakeOp::Read, INDEX_PATH.to_string())]);
        };
        clean_pass(); // nobody chose a core: as before this unit existed
        assert!(in_cloud(&fake).is_empty());
        choose(&host, "snes", "nostyra_snes");
        clean_pass(); // chosen and in sync on both sides
        assert!(!in_cloud(&fake).is_empty());
        assert_eq!(change_events(&host), 0);
    }
}

#[test]
fn a_pass_over_named_games_leaves_the_choices_out() {
    let fake = Arc::new(FakeCloudProvider::new());
    let host = TestHost::new("A");
    choose(&host, "snes", "nostyra_snes");
    let request = PassRequest {
        games: Vec::new(),
        choice: None,
        only_changed: false,
    };
    run_pass(&host, &fake_account(&fake), SyncScope::default(), request);
    assert!(fake.calls().is_empty());
}

#[test]
fn a_choice_arriving_during_a_game_counts_from_the_next_play() {
    let fake = Arc::new(FakeCloudProvider::new());
    let account = fake_account(&fake);
    let (a, b) = (TestHost::new("A"), TestHost::new("B"));
    choose(&a, "snes", "snes9x");
    sync_core_choices(&a, &account);

    let cores = scratch();
    add_library(cores.path(), &NOSTYRA_SNES);
    let dirs = [cores.path().to_path_buf()];
    let next_play = || chosen_core_in(b.root(), &dirs, "snes").unwrap().core.id;
    assert_eq!(next_play(), "nostyra_snes");
    let game = b.game("snes", SHA1_A);
    b.start_session(&game);
    let held = |host: &TestHost| {
        let session = host.0.session.lock().unwrap();
        session.as_ref().map(|s| (s.game_id, s.unit_keys.clone()))
    };
    let running = held(&b);
    assert!(running.is_some());
    assert_eq!(pass(&b, &account).synced_units, 1);
    assert_eq!(held(&b), running, "the session goes on as it was");
    assert_eq!(next_play(), "snes9x");
}

#[test]
fn a_choice_made_during_a_download_is_not_replaced_by_it() {
    let fake = Arc::new(FakeCloudProvider::new());
    let account = fake_account(&fake);
    let (a, b) = (TestHost::new("A"), TestHost::new("B"));
    choose(&a, "snes", "older");
    sync_core_choices(&a, &account);
    let clicking = b.clone();
    fake.set_hook(Some(Arc::new(move |op, path: &str| {
        if op == FakeOp::Read && path.contains("/blobs/") {
            choose(&clicking, "snes", "newer");
        }
    })));
    let cancelled = sync_core_choices(&b, &account);
    assert!(
        matches!(
            cancelled,
            Some(UnitResult::Failed(cloud_sync::SyncUnitError::Cancelled))
        ),
        "{cancelled:?}"
    );
    fake.set_hook(None);
    assert_eq!(read_core_choice(b.root(), "snes").as_deref(), Some("newer"));
    // File times have whole seconds in the cloud: move the click clearly behind A's.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let file = b.root().join("config/core-choices/snes.json");
    let file = std::fs::File::options().write(true).open(file).unwrap();
    file.set_modified(later).unwrap();
    assert_eq!(sent(sync_core_choices(&b, &account)), ["snes.json"]);
    pass(&a, &account);
    assert_eq!(read_core_choice(a.root(), "snes").as_deref(), Some("newer"));
}

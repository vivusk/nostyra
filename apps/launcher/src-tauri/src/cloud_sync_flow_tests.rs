//! Launcher cloud flows over two simulated PCs: pull before play, push after the
//! session, pending changes never uploaded before play (r2 OQ1), conflicts resolved
//! both ways before play (r3 F1) and from the Detail chip.

use std::sync::Arc;

use cloud_sync::providers::fake_cloud_provider::{FakeCloudProvider, FakeOp};
use cloud_sync::{unit_backups_dir, SyncOptions, SyncScope, INDEX_PATH};

use crate::app_events::CLOUD_POST_SESSION_SYNC;
use crate::cloud_game_result::SyncGameResult;
use crate::cloud_library_pass::{run_pass, PassGame, PassRequest};
use crate::cloud_provider_factory::local_folder;
use crate::cloud_sync_jobs::run_post_session_job;
use crate::cloud_test_harness::{fake_account, generation, TestHost, SHA1_A, SHA1_B, SYSTEM};
use crate::commands::cloud_sync_commands::{resolve_options, ConflictChoice};

#[test]
fn pulled_before_play_and_pushed_after_the_session_with_a_local_folder() {
    let folder = tempfile::tempdir().unwrap();
    let account = local_folder(folder.path());
    let (a, b) = (TestHost::new("PC-A"), TestHost::new("PC-B"));
    let (ta, tb) = (a.game(SYSTEM, SHA1_A), b.game(SYSTEM, SHA1_A));
    assert_ne!(a.save_dir(&ta).file_name(), b.save_dir(&tb).file_name());
    a.write(&ta, "save.srm", b"v1");
    assert_eq!(a.sync_both(&account, &ta), SyncGameResult::Synced);
    assert_eq!(
        b.pre_play(&account, &tb, SyncOptions::pull_only()),
        SyncGameResult::Synced
    );
    assert_eq!(b.read(&tb, "save.srm").unwrap(), b"v1");
    // Session on B writes, then the post-session push; A pulls it before its next play.
    b.start_session(&tb);
    b.write(&tb, "save.srm", b"v2");
    *b.0.session.lock().unwrap() = None;
    let request = b.request(&account, &tb, SyncOptions::both());
    run_post_session_job(&b, &request, 42);
    let events = b.0.events.lock().unwrap();
    let sync: Vec<_> = events
        .iter()
        .filter(|(event, _)| event == CLOUD_POST_SESSION_SYNC)
        .map(|(_, payload)| payload.clone())
        .collect();
    assert_eq!(
        sync,
        [
            serde_json::json!({ "gameId": 1, "syncId": 42, "result": null }),
            serde_json::json!({ "gameId": 1, "syncId": 42, "result": { "kind": "synced" } }),
        ]
    );
    assert_eq!(
        a.pre_play(&account, &ta, SyncOptions::pull_only()),
        SyncGameResult::Synced
    );
    assert_eq!(a.read(&ta, "save.srm").unwrap(), b"v2");
}

#[test]
fn pending_local_changes_wait_for_the_session_end() {
    let fake = Arc::new(FakeCloudProvider::new());
    let account = fake_account(&fake);
    let (a, b) = (TestHost::new("PC-A"), TestHost::new("PC-B"));
    let (ta, tb) = (a.game(SYSTEM, SHA1_A), b.game(SYSTEM, SHA1_A));
    let unit = &a.units(&ta)[0];
    a.write(&ta, "save.srm", b"v1");
    a.sync_both(&account, &ta);
    b.pre_play(&account, &tb, SyncOptions::pull_only());
    b.write(&tb, "save.srm", b"v2");
    fake.clear_calls();
    assert_eq!(
        b.pre_play(&account, &tb, SyncOptions::pull_only()),
        SyncGameResult::Synced
    );
    let uploads = fake
        .calls()
        .into_iter()
        .filter(|(op, _)| matches!(op, FakeOp::Write | FakeOp::WriteLarge))
        .count();
    assert_eq!(uploads, 0, "nothing uploaded before play");
    assert_eq!(generation(&fake, unit), 1);
    assert_eq!(b.sync_both(&account, &tb), SyncGameResult::Synced);
    assert_eq!(generation(&fake, unit), 2, "pushed after the session");
}

/// The player reads why, the game may start (and finishes the save), and then it syncs.
#[test]
fn a_half_written_memory_stick_is_not_synced_before_the_next_start() {
    let fake = Arc::new(FakeCloudProvider::new());
    let account = fake_account(&fake);
    let a = TestHost::new("PC-A");
    let ta = a.game(SYSTEM, SHA1_A);
    let list = "complete.nostyra.tmp";
    a.write(&ta, list, b"PSP/SAVEDATA/X/DATA.BIN\nend");
    let skipped = SyncGameResult::Skipped {
        reason: "A save was interrupted. Start the game once, then sync.".to_string(),
    };
    let before_play = a.pre_play(&account, &ta, SyncOptions::pull_only());
    assert_eq!(before_play, skipped);
    assert_eq!(a.sync_both(&account, &ta), skipped);
    assert!(fake.paths().is_empty());
    std::fs::remove_file(a.save_dir(&ta).join(list)).unwrap();
    assert_eq!(a.sync_both(&account, &ta), SyncGameResult::Synced);
}

/// A has v1 in the cloud, B has its own w1 (first sync on B): a conflict.
fn conflicted() -> (Arc<FakeCloudProvider>, TestHost, TestHost) {
    let fake = Arc::new(FakeCloudProvider::new());
    let account = fake_account(&fake);
    let (a, b) = (TestHost::new("PC-A"), TestHost::new("PC-B"));
    let (ta, tb) = (a.game(SYSTEM, SHA1_A), b.game(SYSTEM, SHA1_A));
    a.write(&ta, "save.srm", b"v1");
    a.sync_both(&account, &ta);
    b.write(&tb, "save.srm", b"w1");
    (fake, a, b)
}

#[test]
fn pre_play_conflict_keep_local_uploads_only_after_the_session() {
    let (fake, a, b) = conflicted();
    let account = fake_account(&fake);
    let (ta, tb) = (a.game(SYSTEM, SHA1_A), b.game(SYSTEM, SHA1_A));
    let unit = b.units(&tb)[0].clone();
    match b.pre_play(&account, &tb, SyncOptions::pull_only()) {
        SyncGameResult::Conflict {
            files,
            local_time,
            remote_time,
            remote_device,
        } => {
            assert_eq!(files, ["save.srm"]);
            assert!(local_time.is_some() && remote_time.is_some());
            assert!(remote_device.is_some());
        }
        other => panic!("{other:?}"),
    }
    let keep = resolve_options(ConflictChoice::KeepLocal, true);
    assert_eq!(b.pre_play(&account, &tb, keep), SyncGameResult::Synced);
    assert_eq!(generation(&fake, &unit), 1, "no upload before play");
    assert_eq!(b.read(&tb, "save.srm").unwrap(), b"w1");
    assert_eq!(
        b.sync_both(&account, &tb),
        SyncGameResult::Synced,
        "no second conflict"
    );
    assert_eq!(generation(&fake, &unit), 2);
    let backups = std::fs::read_dir(unit_backups_dir(b.root(), &unit.key())).unwrap();
    let names: Vec<String> = backups
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.iter().any(|name| name.ends_with("-cloud")),
        "{names:?}"
    );
    assert_eq!(
        a.pre_play(&account, &ta, SyncOptions::pull_only()),
        SyncGameResult::Synced
    );
    assert_eq!(a.read(&ta, "save.srm").unwrap(), b"w1");
}

#[test]
fn pre_play_conflict_use_remote_pulls_before_the_runner_starts() {
    let (fake, _a, b) = conflicted();
    let account = fake_account(&fake);
    let tb = b.game(SYSTEM, SHA1_A);
    let unit = b.units(&tb)[0].clone();
    let use_cloud = resolve_options(ConflictChoice::UseRemote, true);
    assert_eq!(b.pre_play(&account, &tb, use_cloud), SyncGameResult::Synced);
    assert_eq!(b.read(&tb, "save.srm").unwrap(), b"v1");
    assert_eq!(generation(&fake, &unit), 1);
    assert!(
        unit_backups_dir(b.root(), &unit.key()).is_dir(),
        "local copy kept"
    );
}

#[test]
fn detail_chip_resolution_is_a_full_sync() {
    let (fake, _a, b) = conflicted();
    let account = fake_account(&fake);
    let tb = b.game(SYSTEM, SHA1_A);
    let unit = b.units(&tb)[0].clone();
    let options = resolve_options(ConflictChoice::KeepLocal, false);
    let request = b.request(&account, &tb, options);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let kind = crate::cloud_sync_state::JobKind::Push;
    let result = crate::cloud_sync_jobs::run_game_job(&b, kind, deadline, stop, &request);
    assert_eq!(result, SyncGameResult::Synced);
    assert_eq!(generation(&fake, &unit), 2, "uploaded right away");
    assert!(b.cloud().status().conflict_games.is_empty());
}

#[test]
fn library_pass_reads_the_index_once_and_pulls_only_the_changed_file() {
    let fake = Arc::new(FakeCloudProvider::new());
    let account = fake_account(&fake);
    let (a, b) = (TestHost::new("PC-A"), TestHost::new("PC-B"));
    let (ta, tb) = (a.game(SYSTEM, SHA1_A), b.game(SYSTEM, SHA1_A));
    let (other_a, other_b) = (a.game(SYSTEM, SHA1_B), b.game(SYSTEM, SHA1_B));
    a.write(&ta, "save.srm", b"v1");
    a.write(&ta, "slot1.state", b"unchanged state");
    a.write(&other_a, "save.srm", b"unchanged save");
    for (source, target) in [(&ta, &tb), (&other_a, &other_b)] {
        assert_eq!(a.sync_both(&account, source), SyncGameResult::Synced);
        assert_eq!(b.sync_both(&account, target), SyncGameResult::Synced);
    }
    a.write(&ta, "save.srm", b"version 2");
    assert_eq!(a.sync_both(&account, &ta), SyncGameResult::Synced);
    fake.clear_calls();

    let units = b.units(&tb);
    let prefix = units[0].remote_prefix();
    let summary = run_pass(
        &b,
        &account,
        SyncScope::default(),
        PassRequest {
            games: vec![
                PassGame { game_id: 1, units },
                PassGame {
                    game_id: 2,
                    units: b.units(&other_b),
                },
            ],
            choice: None,
            only_changed: true,
        },
    );

    assert_eq!(summary.synced_units, 1);
    assert_eq!(summary.pending_units, 0);
    assert_eq!(b.read(&tb, "save.srm").unwrap(), b"version 2");
    let calls = fake.calls();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(calls[0], (FakeOp::Read, INDEX_PATH.into()));
    assert_eq!(calls[1], (FakeOp::Read, format!("{prefix}manifest.json")));
    assert_eq!(calls[2].0, FakeOp::Read);
    assert!(calls[2].1.starts_with(&format!("{prefix}blobs/")));
    assert!(calls[2].1.ends_with("/save.srm"));
}

#[test]
fn startup_pass_reports_unfinished_checkpoint_even_when_save_matches_base() {
    let fake = Arc::new(FakeCloudProvider::new());
    let account = fake_account(&fake);
    let host = TestHost::new("android");
    let target = host.game(SYSTEM, SHA1_A);
    host.write(&target, "save.srm", b"saved");
    assert_eq!(host.sync_both(&account, &target), SyncGameResult::Synced);
    let unit = host.units(&target).remove(0);
    let journal = host
        .root()
        .join("android-checkpoints")
        .join(SYSTEM)
        .join(SHA1_A);
    std::fs::create_dir_all(&journal).unwrap();
    std::fs::write(journal.join("save.srm"), b"saved").unwrap();
    std::fs::write(journal.join("pending"), [1, 0]).unwrap();
    let scope = cloud_sync::SyncScope {
        android: true,
        ..Default::default()
    };
    for _ in 0..2 {
        let summary = run_pass(
            &host,
            &account,
            scope,
            PassRequest {
                games: vec![PassGame {
                    game_id: 1,
                    units: vec![unit.clone()],
                }],
                choice: None,
                only_changed: true,
            },
        );
        assert_eq!(summary.pending_units, 1);
        assert!(summary.errors.contains_key(&1));
        assert!(!summary.clean_games.contains(&1));
        assert!(journal.join("needs-resave").exists());
    }
}

#[test]
fn account_switch_preserves_offline_pending_after_new_account_conflict() {
    use crate::mobile_account_saves::snapshot;
    let cloud_a = Arc::new(FakeCloudProvider::new());
    let cloud_b = Arc::new(FakeCloudProvider::new());
    let mut account_a = fake_account(&cloud_a);
    let mut account_b = fake_account(&cloud_b);
    account_a.account_key = "account-a".into();
    account_b.account_key = "account-b".into();
    let device = TestHost::new("android");
    let other = TestHost::new("pc-b");
    let target = device.game(SYSTEM, SHA1_A);
    let target_b = other.game(SYSTEM, SHA1_A);
    let unit = device.units(&target).remove(0);

    device.write(&target, "save.srm", b"a-base");
    assert_eq!(
        device.sync_both(&account_a, &target),
        SyncGameResult::Synced
    );
    device.write(&target, "save.srm", b"pending-a");
    other.write(&target_b, "save.srm", b"cloud-b");
    assert_eq!(
        other.sync_both(&account_b, &target_b),
        SyncGameResult::Synced
    );
    snapshot(device.root(), &account_a.account_key, &unit).unwrap();
    assert!(matches!(
        device.sync_both(&account_b, &target),
        SyncGameResult::Conflict { .. }
    ));
    let request = device.request(
        &account_b,
        &target,
        SyncOptions::both().with_choice(cloud_sync::Choice::UseRemote),
    );
    let result = crate::cloud_sync_jobs::run_game_job(
        &device,
        crate::cloud_sync_state::JobKind::Push,
        std::time::Instant::now() + std::time::Duration::from_secs(30),
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
        &request,
    );
    assert_eq!(result, SyncGameResult::Synced);
    assert_eq!(device.read(&target, "save.srm").unwrap(), b"cloud-b");
    snapshot(device.root(), &account_b.account_key, &unit).unwrap();
    let mut request = device.request(&account_a, &target, SyncOptions::both());
    request.scope.android = true;
    let result = crate::cloud_sync_jobs::run_game_job(
        &device,
        crate::cloud_sync_state::JobKind::Push,
        std::time::Instant::now() + std::time::Duration::from_secs(30),
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
        &request,
    );
    assert_eq!(result, SyncGameResult::Synced);
    assert_eq!(device.read(&target, "save.srm").unwrap(), b"pending-a");
    let check = TestHost::new("pc-a");
    let check_target = check.game(SYSTEM, SHA1_A);
    assert_eq!(
        check.sync_both(&account_a, &check_target),
        SyncGameResult::Synced
    );
    assert_eq!(check.read(&check_target, "save.srm").unwrap(), b"pending-a");
}

#[test]
fn android_drive_slots_require_compatible_core() {
    use system_catalog::{GENESIS, GG, NES, SG1000, SMS, SNES};
    let phone = TestHost::new("phone");

    let dir = tempfile::tempdir().unwrap();
    let account = local_folder(dir.path());
    let pc = TestHost::new("desktop");
    for system in [SNES, GENESIS, SMS, GG, SG1000, NES] {
        let a = pc.game(system.id, SHA1_A);
        let b = phone.game(system.id, SHA1_A);
        let sync = |enabled| {
            let mut request = phone.request(&account, &b, SyncOptions::both());
            request.scope.android = true;
            request.scope.sync_states = enabled;
            crate::cloud_sync_jobs::run_game_job(
                &phone,
                crate::cloud_sync_state::JobKind::Push,
                std::time::Instant::now() + std::time::Duration::from_secs(30),
                Arc::new(std::sync::atomic::AtomicBool::new(false)),
                &request,
            )
        };
        for path in [
            "save.srm",
            "slot0.state",
            "slot0.json",
            "slot0.png",
            "auto.state",
            "web-slot0.state",
            "slot10.state",
            "other.bin",
        ] {
            pc.write(&a, path, b"pc");
        }
        assert_eq!(pc.sync_both(&account, &a), SyncGameResult::Synced);
        assert_eq!(sync(false), SyncGameResult::Synced);
        assert_eq!(phone.read(&b, "save.srm").unwrap(), b"pc");
        assert_eq!(phone.read(&b, "slot0.state"), None);
        assert_eq!(sync(true), SyncGameResult::Synced);
        for path in [
            "auto.state",
            "web-slot0.state",
            "slot10.state",
            "other.bin",
            "slot0.png",
        ] {
            assert_eq!(phone.read(&b, path), None);
        }
        let shared = system.id != NES.id;
        for path in ["slot0.state", "slot0.json"] {
            assert_eq!(
                phone.read(&b, path),
                shared.then(|| b"pc".to_vec()),
                "{} {path}",
                system.id
            );
        }
        phone.write(&b, "slot9.state", b"phone");
        phone.write(&b, "slot9.json", b"info");
        assert_eq!(sync(true), SyncGameResult::Synced);
        assert_eq!(pc.sync_both(&account, &a), SyncGameResult::Synced);
        assert_eq!(
            pc.read(&a, "slot9.state"),
            shared.then(|| b"phone".to_vec())
        );
        if shared {
            pc.write(&a, "slot9.state", b"pc changed");
            phone.write(&b, "slot9.state", b"phone changed");
            assert_eq!(pc.sync_both(&account, &a), SyncGameResult::Synced);
            assert!(matches!(sync(true), SyncGameResult::Conflict { .. }));
            assert_eq!(phone.read(&b, "slot9.state").unwrap(), b"phone changed");
        }
    }
}

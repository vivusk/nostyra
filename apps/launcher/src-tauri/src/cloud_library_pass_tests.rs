use super::*;
use crate::cloud_game_result::SyncGameResult;
use crate::cloud_sync_jobs::record_pass;
use crate::cloud_test_harness::{fake_account, TestHost, SHA1_A, SYSTEM};
use cloud_sync::providers::fake_cloud_provider::FakeCloudProvider;
use cloud_sync::INDEX_PATH;

#[test]
fn cloud_library_pass_keeps_late_and_damaged_saves_pending() {
    for wait in [true, false] {
        let fake = Arc::new(FakeCloudProvider::new());
        if wait {
            fake.set_late_blob_policy(cloud_sync::LateBlobPolicy::FOLDER_CLIENT);
        }
        let account = fake_account(&fake);
        let (a, b) = (TestHost::new("A"), TestHost::new("B"));
        let (ta, tb) = (a.game(SYSTEM, SHA1_A), b.game(SYSTEM, SHA1_A));
        a.write(&ta, "save.srm", b"save");
        assert_eq!(a.sync_both(&account, &ta), SyncGameResult::Synced);
        fake.remove(
            &fake
                .paths()
                .into_iter()
                .find(|p| p.contains("/blobs/"))
                .unwrap(),
        );
        let summary = run_pass(
            &b,
            &account,
            SyncScope::default(),
            PassRequest {
                games: vec![PassGame {
                    game_id: 1,
                    units: b.units(&tb),
                }],
                choice: None,
                only_changed: true,
            },
        );
        assert_eq!(summary.pending_units, 1);
        assert_eq!(summary.synced_units, 0);
        assert!(!summary.clean_games.contains(&1));
        assert_eq!(summary.waiting_for_sync_app, wait);
        if wait {
            assert_eq!(
                b.pre_play(&account, &tb, SyncOptions::pull_only()),
                SyncGameResult::Skipped {
                    reason: "waiting for your sync app to finish copying this save".into()
                }
            );
            crate::cloud_unit_guard::remove_unit_bases(b.root(), SYSTEM, SHA1_A).unwrap();
            assert!(
                !cloud_sync::BaseManifestStore::new(b.root(), &account.account_key)
                    .late_blob_path(&b.units(&tb)[0])
                    .exists()
            );
        }
    }
}

#[test]
fn cloud_library_pass_retries_pre_play_pending_before_index_arrives() {
    for escalate in [false, true] {
        let fake = Arc::new(FakeCloudProvider::new());
        fake.set_late_blob_policy(cloud_sync::LateBlobPolicy {
            min_attempts: 3,
            min_wait: Duration::ZERO,
        });
        let account = fake_account(&fake);
        let (a, b) = (TestHost::new("A"), TestHost::new("B"));
        let (ta, tb) = (a.game(SYSTEM, SHA1_A), b.game(SYSTEM, SHA1_A));
        a.write(&ta, "save.srm", b"save");
        assert_eq!(a.sync_both(&account, &ta), SyncGameResult::Synced);
        let path = fake
            .paths()
            .into_iter()
            .find(|p| p.contains("/blobs/"))
            .unwrap();
        let blob = fake.get(&path).unwrap();
        fake.remove(&path);
        fake.remove(INDEX_PATH);
        assert!(matches!(
            b.pre_play(&account, &tb, SyncOptions::pull_only()),
            SyncGameResult::Skipped { .. }
        ));
        let pass = || {
            run_pass(
                &b,
                &account,
                SyncScope::default(),
                PassRequest {
                    games: vec![PassGame {
                        game_id: 1,
                        units: b.units(&tb),
                    }],
                    choice: None,
                    only_changed: true,
                },
            )
        };
        let waiting = pass();
        assert!(waiting.waiting_for_sync_app);
        assert_eq!(waiting.pending_units, 1);
        assert!(!waiting.clean_games.contains(&1));
        record_pass(b.cloud(), &account, &waiting);
        assert_eq!(
            b.cloud().status().last_result.as_deref(),
            Some("waiting for sync app")
        );

        if escalate {
            let damaged = pass();
            assert_eq!(damaged.pending_units, 1);
            assert!(!damaged.clean_games.contains(&1));
            record_pass(b.cloud(), &account, &damaged);
            assert_eq!(b.cloud().status().last_result.as_deref(), Some("errors: 1"));
            assert!(b.cloud().status().game_errors.contains_key(&1));
        }
        fake.put(&path, &blob);
        let recovered = pass();
        assert_eq!(recovered.synced_units, 1);
        record_pass(b.cloud(), &account, &recovered);
        assert_eq!(b.cloud().status().last_result.as_deref(), Some("ok"));
        assert!(b.cloud().status().game_errors.is_empty());
        assert_eq!(b.read(&tb, "save.srm").unwrap(), b"save");
        // Escalation also flags the index for repair by the originating device.
        if !escalate {
            assert_eq!(pass().synced_units, 0);
        }
    }
}

use crate::providers::fake_cloud_provider::{FakeCloudProvider, FakeOp};
use crate::sync_test_harness::Pc;
use crate::{read_index, LateBlobPolicy, SyncOptions, SyncStatus};
use std::time::Duration;

fn missing_blob() -> (FakeCloudProvider, Pc, String) {
    let fake = FakeCloudProvider::new();
    fake.set_late_blob_policy(LateBlobPolicy {
        min_attempts: 3,
        min_wait: Duration::ZERO,
    });
    let (a, b) = (Pc::new("A"), Pc::new("B"));
    let (ua, ub) = (a.game("G"), b.game("G"));
    a.write(&ua, "save.srm", b"old");
    a.sync_ok(&fake, &ua);
    b.sync_ok(&fake, &ub);
    a.write(&ua, "save.srm", b"newer");
    a.sync_ok(&fake, &ua);
    let path = fake
        .paths()
        .into_iter()
        .find(|p| p.contains("/blobs/2-"))
        .unwrap();
    fake.remove(&path);
    fake.clear_calls();
    (fake, b, path)
}

#[test]
fn manifest_first_preserves_local_and_base_until_blob_arrives() {
    let (fake, b, blob) = missing_blob();
    let unit = b.game("G");
    let path = b.bases.late_blob_path(&unit);
    let before = b.base(&unit);
    b.write(&unit, "slot1.state", b"pending local change");
    for _ in 0..2 {
        let out = b.sync(&fake, &unit, SyncOptions::both()).unwrap();
        assert_eq!(
            out.status,
            SyncStatus::RemotePending {
                paths: vec!["save.srm".into()]
            }
        );
        assert!(out.pushed.is_empty());
        assert_eq!(b.base(&unit), before);
        assert_eq!(b.read(&unit, "save.srm").unwrap(), b"old");
        assert!(path.is_file());
    }
    assert!(fake
        .calls()
        .iter()
        .all(|(op, _)| !matches!(op, FakeOp::Write | FakeOp::WriteLarge)));
    fake.put(&blob, b"newer");
    b.sync_ok(&fake, &unit);
    assert_eq!(b.read(&unit, "save.srm").unwrap(), b"newer");
    assert!(!path.exists());
}

#[test]
fn corrupt_wait_state_restarts_count_and_only_full_sync_flags_repair() {
    for options in [SyncOptions::pull_only(), SyncOptions::both()] {
        let (fake, b, blob) = missing_blob();
        fake.put(&blob, b"damaged");
        let unit = b.game("G");
        let run = || b.sync(&fake, &unit, options).unwrap().status;
        assert!(matches!(run(), SyncStatus::RemotePending { .. }));
        std::fs::write(b.bases.late_blob_path(&unit), b"bad json").unwrap();
        for _ in 0..2 {
            assert!(matches!(run(), SyncStatus::RemotePending { .. }));
        }
        assert!(matches!(run(), SyncStatus::RemoteInconsistent { .. }));
        let (index, _) = read_index(&fake).unwrap();
        assert_eq!(
            index.units[&unit.key()].repair.len(),
            usize::from(options == SyncOptions::both())
        );
    }
}

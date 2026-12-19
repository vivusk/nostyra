use crate::{
    android_account_saves::snapshot,
    cloud_game_result::SyncGameResult::{self, *},
    cloud_provider_factory::{
        cached_folder, document_folder_account, local_folder, AccountState, CloudAccount,
    },
    cloud_sync_jobs::{run_game_job, run_within_budget},
    cloud_sync_state::JobKind,
    cloud_test_harness::{fake_account, ps2_system, TestHost, SHA1_A, SHA1_B},
};
use cloud_sync::{
    providers::{
        fake_cloud_provider::FakeCloudProvider,
        fs_document_tree::{Fault, FsDocumentTree},
    },
    BaseManifestStore, SyncOptions,
};
use std::{
    fs,
    sync::Arc,
    time::{Duration, Instant},
};
use system_catalog::NES;

fn folder(host: &TestHost, tree: &Arc<FsDocumentTree>, id: &str) -> CloudAccount {
    document_folder_account(tree.clone(), id, host.root(), &host.root().join("scratch")).unwrap()
}
fn sync(host: &TestHost, account: &CloudAccount, options: SyncOptions) -> SyncGameResult {
    let mut req = host.request(account, &host.game(NES.id, SHA1_A), options);
    req.scope.android = true;
    run_game_job(
        host,
        JobKind::Push,
        Instant::now() + Duration::from_secs(3),
        Arc::default(),
        &req,
    )
}

#[test]
fn round_trip_preserves_desktop_only_files_and_units() {
    let dir = tempfile::tempdir().unwrap();
    let tree = Arc::new(FsDocumentTree::new(dir.path()));
    let phone = TestHost::new("android");
    let pc = TestHost::new("desktop");
    let desktop = local_folder(dir.path());
    let mobile = folder(&phone, &tree, "original");
    let game = pc.game(NES.id, SHA1_A);
    let target = phone.game(NES.id, SHA1_A);
    let excluded = ["auto.state", "web-slot0.state", "slot0.state", "slot0.json"];
    for file in excluded {
        pc.write(&game, file, b"only on desktop");
    }
    pc.write(&game, "save.srm", b"pc");
    let ps = pc.game(ps2_system(), SHA1_B);
    pc.write(&ps, "save.srm", b"desktop");
    let card = pc.units(&ps)[1].local_dir().join("card.ps2");
    fs::create_dir_all(card.parent().unwrap()).unwrap();
    fs::write(&card, b"card").unwrap();
    assert_eq!(pc.sync_both(&desktop, &ps), Synced);
    assert_eq!(pc.sync_both(&desktop, &game), Synced);
    assert_eq!(sync(&phone, &mobile, SyncOptions::both()), Synced);
    assert_eq!(phone.read(&target, "save.srm").unwrap(), b"pc");
    for file in excluded {
        assert!(phone.read(&target, file).is_none());
    }
    phone.write(&target, "save.srm", b"phone");
    let same = folder(&phone, &tree, "original");
    assert_eq!(same.account_key, mobile.account_key);
    let base = BaseManifestStore::new(phone.root(), &same.account_key);
    let unit = phone.units(&target).remove(0);
    assert!(base.load(&unit).unwrap().is_some());
    assert_eq!(sync(&phone, &same, SyncOptions::both()), Synced);
    let moved = folder(&phone, &tree, "renamed");
    assert_ne!(moved.account_key, same.account_key);
    assert_eq!(sync(&phone, &moved, SyncOptions::both()), Synced);
    assert_eq!(pc.sync_both(&desktop, &game), Synced);
    assert_eq!(pc.read(&game, "save.srm").unwrap(), b"phone");
    let fresh = TestHost::new("other");
    let g = fresh.game(NES.id, SHA1_A);
    assert_eq!(fresh.sync_both(&desktop, &g), Synced);
    for file in excluded {
        assert_eq!(fresh.read(&g, file).unwrap(), b"only on desktop");
    }
    let ps = fresh.game(ps2_system(), SHA1_B);
    assert_eq!(fresh.sync_both(&desktop, &ps), Synced);
    assert_eq!(fresh.read(&ps, "save.srm").unwrap(), b"desktop");
    assert_eq!(
        fs::read(fresh.units(&ps)[1].local_dir().join("card.ps2")).unwrap(),
        b"card"
    );
}

#[test]
fn switching_from_drive_or_folder_preserves_offline_snapshot() {
    for drive in [true, false] {
        let phone = TestHost::new("android");
        let pc = TestHost::new("desktop");
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let first = if drive {
            fake_account(&Arc::new(FakeCloudProvider::new()))
        } else {
            folder(&phone, &Arc::new(FsDocumentTree::new(a.path())), "a")
        };
        let second = folder(&phone, &Arc::new(FsDocumentTree::new(b.path())), "b");
        let game = phone.game(NES.id, SHA1_A);
        let other = pc.game(NES.id, SHA1_A);
        phone.write(&game, "save.srm", b"first");
        assert_eq!(sync(&phone, &first, SyncOptions::both()), Synced);
        phone.write(&game, "save.srm", b"pending");
        pc.write(&other, "save.srm", b"other");
        assert_eq!(pc.sync_both(&local_folder(b.path()), &other), Synced);
        let unit = phone.units(&game).remove(0);
        snapshot(phone.root(), &first.account_key, &unit).unwrap();
        assert!(BaseManifestStore::new(phone.root(), &second.account_key)
            .load(&unit)
            .unwrap()
            .is_none());
        assert!(matches!(
            sync(&phone, &second, SyncOptions::both()),
            Conflict { .. }
        ));
        assert_eq!(
            sync(
                &phone,
                &second,
                SyncOptions::both().with_choice(cloud_sync::Choice::UseRemote)
            ),
            Synced
        );
        assert_eq!(phone.read(&game, "save.srm").unwrap(), b"other");
        snapshot(phone.root(), &second.account_key, &unit).unwrap();
        assert_eq!(sync(&phone, &first, SyncOptions::both()), Synced);
        assert_eq!(phone.read(&game, "save.srm").unwrap(), b"pending");
    }
}

#[test]
fn denial_invalidates_cache_without_changing_base_and_budget_frees_slot() {
    let dir = tempfile::tempdir().unwrap();
    let tree = Arc::new(FsDocumentTree::new(dir.path()));
    let h = TestHost::new("android");
    let game = h.game(NES.id, SHA1_A);
    let get = |uri| match cached_folder(h.cloud(), "id", uri, || Ok(folder(&h, &tree, "id"))) {
        AccountState::Ready(a) => a,
        _ => panic!(),
    };
    let a = get("uri");
    h.write(&game, "save.srm", b"first");
    tree.inject(Fault::Delay(Duration::from_millis(100)));
    std::thread::scope(|s| {
        let job = s.spawn(|| sync(&h, &a, SyncOptions::both()));
        let end = Instant::now() + Duration::from_secs(2);
        while !h.cloud().job_running() && Instant::now() < end {
            std::thread::yield_now();
        }
        assert!(Arc::ptr_eq(&a.provider, &get("uri").provider));
        assert!(h.cloud().job_running());
        assert_eq!(job.join().unwrap(), Synced);
    });
    let path = BaseManifestStore::new(h.root(), &a.account_key).path_for(&h.units(&game)[0]);
    let base = fs::read(&path).unwrap();
    tree.inject(Fault::Denied);
    assert!(matches!(sync(&h, &a, SyncOptions::both()), Skipped { .. }));
    assert!(h.cloud().status().auth_expired);
    let b = get("uri");
    assert!(!Arc::ptr_eq(&a.provider, &b.provider));
    assert_eq!(fs::read(path).unwrap(), base);
    assert_eq!(h.read(&game, "save.srm").unwrap(), b"first");
    assert_eq!(sync(&h, &b, SyncOptions::both()), Synced);
    assert!(!Arc::ptr_eq(&b.provider, &get("changed").provider));
    tree.inject(Fault::Delay(Duration::from_secs(3)));
    let req = h.request(&b, &game, SyncOptions::pull_only());
    let started = Instant::now();
    assert_eq!(
        run_within_budget(&h, req, Duration::from_millis(60)),
        Offline
    );
    assert!(h.cloud().wait_for_no_job(Duration::from_millis(500)));
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[path = "cloud_android_folder_probe_tests.rs"]
mod probe_tests;

#[test]
fn denied_index_expires_only_its_provider_then_recovers() {
    use crate::{
        cloud_library_pass::{run_pass, PassRequest},
        cloud_sync_jobs::record_pass,
    };
    let dir = tempfile::tempdir().unwrap();
    let tree = Arc::new(FsDocumentTree::new(dir.path()));
    let host = TestHost::new("android");
    let get = |id| match cached_folder(host.cloud(), id, id, || Ok(folder(&host, &tree, id))) {
        AccountState::Ready(a) => a,
        _ => panic!(),
    };
    let scan = |account| {
        let summary = run_pass(
            &host,
            account,
            cloud_sync::SyncScope {
                android: true,
                ..Default::default()
            },
            PassRequest {
                games: vec![],
                choice: None,
                only_changed: true,
            },
        );
        record_pass(host.cloud(), account, &summary);
        host.cloud().status().auth_expired
    };
    let first = get("first");
    tree.inject(Fault::Denied);
    assert!(scan(&first));
    let restored = get("first");
    assert!(!Arc::ptr_eq(&first.provider, &restored.provider));
    assert!(!scan(&restored));
    let next = get("next");
    assert_ne!(restored.account_key, next.account_key);
    tree.inject(Fault::Denied);
    assert!(!scan(&restored));
    assert_eq!(host.cloud().status().last_result.as_deref(), Some("ok"));
    assert!(Arc::ptr_eq(&next.provider, &get("next").provider));
    assert!(!scan(&next));
}

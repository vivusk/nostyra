use super::*;
use crate::providers::fs_document_tree::{Fault, FsDocumentTree};
use std::time::Duration;

fn provider(dir: &Path, tree: &Arc<FsDocumentTree>) -> DocumentFolderProvider {
    DocumentFolderProvider::new(
        tree.clone(),
        &dir.join("cache"),
        dir.join("intents"),
        "Phone",
    )
    .unwrap()
}
fn setup() -> (
    tempfile::TempDir,
    Arc<FsDocumentTree>,
    DocumentFolderProvider,
) {
    let dir = tempfile::tempdir().unwrap();
    let tree = Arc::new(FsDocumentTree::new(dir.path()));
    let p = provider(dir.path(), &tree);
    (dir, tree, p)
}
const FILE: &str = "games/g/manifest.json";

#[test]
fn round_trip_and_paths() {
    let (dir, _, p) = setup();
    assert_eq!(p.read(FILE), Err(CloudError::NotFound));
    let rev = p.write(FILE, b"one", None).unwrap();
    assert_eq!(p.read(FILE).unwrap(), (b"one".to_vec(), rev.clone()));
    assert_eq!(
        p.write("missing", b"", Some(&rev)),
        Err(CloudError::RevMismatch)
    );
    p.write(FILE, b"two", Some(&rev)).unwrap();
    assert_eq!(
        p.write(FILE, b"stale", Some(&rev)),
        Err(CloudError::RevMismatch)
    );
    for bad in ["", "/a", "a/../b", "a\\b", "foo//bar", "NUL"] {
        assert!(p.read(bad).is_err());
        assert!(p.write(bad, b"", None).is_err());
        assert!(p.delete_dir(bad).is_err());
    }
    let folder = dir.path().join("nostyra-cloud/v1/games/g");
    for name in [
        "data.tmp",
        "manifest-PHONE.json",
        "manifest (conflicted copy).json",
        "a.sync-conflict-1.json",
        ".syncthing.save",
        "~syncthing~save",
    ] {
        fs::write(folder.join(name), b"").unwrap();
        assert_eq!(
            p.read(&format!("games/g/{name}")),
            Err(CloudError::NotFound)
        );
    }
    p.write("games/g/blobs/a", b"x", None).unwrap();
    let names: Vec<_> = p
        .list("games/g")
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, ["blobs", "manifest.json"]);
    for _ in 0..2 {
        p.delete(FILE).unwrap();
        p.delete_dir("games/g/blobs").unwrap();
    }
    assert!(p.list("games/g").unwrap().is_empty());
}

#[test]
fn recover_across_restarts() {
    let (dir, t, p) = setup();
    for (fault, data) in [
        (Fault::Cut(0), &b"first"[..]),
        (Fault::Cut(2), b"second"),
        (Fault::IgnoreTruncate, b"new"),
        (Fault::Cut(20), b"done"),
    ] {
        t.inject(fault);
        assert!(matches!(
            p.write(FILE, data, None),
            Err(CloudError::Other(_))
        ));
        assert_eq!(provider(dir.path(), &t).read(FILE).unwrap().0, data);
        assert!(fs::read_dir(dir.path().join("intents"))
            .unwrap()
            .next()
            .is_none());
    }
    t.inject(Fault::Cut(1));
    assert!(p.write(FILE, b"test", None).is_err());
    fs::write(
        dir.path().join("nostyra-cloud/v1").join(FILE),
        b"test-elsewhere",
    )
    .unwrap();
    assert_eq!(p.read(FILE).unwrap().0, b"test-elsewhere");
}

#[test]
fn failed_replay_is_not_an_absent_manifest() {
    let (_dir, tree, p) = setup();
    p.write(FILE, b"old", None).unwrap();
    tree.inject(Fault::Cut(2));
    assert!(p.write(FILE, b"updated", None).is_err());
    tree.inject(Fault::MissingOnImport);
    assert!(matches!(p.read(FILE), Err(CloudError::Other(_))));
    tree.inject(Fault::MissingOnImport);
    let mut out = Vec::new();
    assert!(matches!(
        p.read_to(FILE, &mut out),
        Err(CloudError::Other(_))
    ));
    assert!(out.is_empty());
    assert_eq!(p.read(FILE).unwrap().0, b"updated");
}

#[test]
fn faults_and_deadlines() {
    let (_dir, t, p) = setup();
    t.inject(Fault::Denied);
    assert_eq!(p.read(FILE), Err(CloudError::AuthExpired));
    t.inject(Fault::Full);
    assert_eq!(p.write(FILE, b"abc", None), Err(CloudError::QuotaFull));
    let view = |ms| {
        p.budgeted(RequestBudget::until(
            Instant::now() + Duration::from_millis(ms),
        ))
        .unwrap()
    };
    assert_eq!(view(0).read(FILE), Err(CloudError::Offline));
    t.inject(Fault::Delay(Duration::from_secs(1)));
    assert_eq!(view(10).list(""), Err(CloudError::Offline));
}

#[test]
fn streaming_and_scratch_lifetime() {
    let (dir, t, p) = setup();
    let cache = dir.path().join("cache");
    let sub = fs::read_dir(&cache)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let view = p.budgeted(RequestBudget::BACKGROUND).unwrap();
    p.write(FILE, b"abc", None).unwrap();
    assert_eq!(view.read(FILE).unwrap().0, b"abc");
    drop(view);
    assert!(sub.exists());
    fs::remove_dir(&sub).unwrap();
    p.write(FILE, b"two", None).unwrap();
    let len = MAX_METADATA_BYTES + 1;
    let rev = p
        .write_large("big", &mut std::io::repeat(1).take(len), len)
        .unwrap();
    assert!(matches!(p.read("big"), Err(CloudError::Other(_))));
    struct Sink<F: Fn()>(u64, F);
    impl<F: Fn()> Write for Sink<F> {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if self.0 == 0 {
                (self.1)();
            }
            self.0 += b.len() as u64;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut sink = Sink(0, || {
        let _second = provider(dir.path(), &t);
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 2);
        assert_eq!(fs::read_dir(&sub).unwrap().count(), 1);
    });
    assert_eq!(p.read_to("big", &mut sink).unwrap(), rev);
    assert_eq!(sink.0, len);
    assert_eq!(fs::read_dir(&sub).unwrap().count(), 0);
    drop(p);
    assert!(!sub.exists());
}

#[test]
#[ignore = "1,000-unit document folder baseline"]
fn unchanged_document_folder_baseline() {
    let (_dir, _, provider) = setup();
    let pc = crate::sync_test_harness::Pc::new("Phone");
    let units: Vec<_> = (0..1000)
        .map(|n| {
            let unit = crate::SyncUnit::game(
                system_catalog::SNES.id,
                &format!("{n:040x}"),
                pc.root().join(format!("Fixture-{n}")),
            )
            .unwrap();
            pc.write(&unit, ipc_protocol::SRAM_FILE_NAME, &[n as u8; 8192]);
            pc.sync_ok(&provider, &unit);
            unit
        })
        .collect();
    let start = Instant::now();
    for unit in units {
        pc.sync_ok(&provider, &unit);
    }
    eprintln!(
        "1,000 unchanged full unit syncs over FsDocumentTree in {:?}",
        start.elapsed()
    );
}

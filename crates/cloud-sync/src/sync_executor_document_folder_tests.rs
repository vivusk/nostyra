use crate::{
    providers::fs_document_tree::FsDocumentTree,
    sync_test_harness::{local_folder, Pc},
    Choice, CloudStorageProvider, DocumentFolderProvider, SyncOptions, SyncStatus,
};
use std::sync::Arc;

#[test]
fn desktop_and_documents_share_revisions_conflicts_and_tombstones() {
    let (dir, desktop) = local_folder();
    let (a, b) = (Pc::new("Desktop"), Pc::new("Phone"));
    let (ua, ub) = (a.game("A"), b.game("B"));
    let docs = DocumentFolderProvider::new(
        Arc::new(FsDocumentTree::new(dir.path())),
        &b.root().join("cache"),
        b.root().join("intents"),
        "Phone",
    )
    .unwrap();
    let file = "save.srm";
    a.write(&ua, file, b"first");
    a.sync_ok(&desktop, &ua);
    let blob = walkdir::WalkDir::new(desktop.root())
        .into_iter()
        .map(Result::unwrap)
        .find(|e| e.file_name() == file)
        .unwrap()
        .into_path();
    let data = std::fs::read(&blob).unwrap();
    std::fs::remove_file(&blob).unwrap();
    assert!(matches!(
        b.sync(&docs, &ub, SyncOptions::both()).unwrap().status,
        SyncStatus::RemotePending { .. }
    ));
    std::fs::write(blob, data).unwrap();
    b.sync_ok(&docs, &ub);
    assert_eq!(b.read(&ub, file).unwrap(), b"first");
    b.write(&ub, file, b"second");
    b.sync_ok(&docs, &ub);
    let manifest = format!("{}manifest.json", ua.remote_prefix());
    assert_eq!(
        desktop.read(&manifest).unwrap(),
        docs.read(&manifest).unwrap()
    );
    a.sync_ok(&desktop, &ua);
    assert_eq!(a.read(&ua, file).unwrap(), b"second");
    a.write(&ua, file, b"third");
    b.write(&ub, file, b"fourth");
    a.sync_ok(&desktop, &ua);
    assert_eq!(
        b.sync(&docs, &ub, SyncOptions::both())
            .unwrap()
            .conflicts
            .len(),
        1
    );
    b.sync_choosing(&docs, &ub, Choice::KeepLocal);
    a.sync_ok(&desktop, &ua);
    assert_eq!(a.read(&ua, file).unwrap(), b"fourth");
    // An entirely empty save folder activates the planner's restore safeguard.
    let slot = "slot1.state";
    b.write(&ub, slot, b"state");
    b.sync_ok(&docs, &ub);
    a.sync_ok(&desktop, &ua);
    assert_eq!(a.read(&ua, slot).unwrap(), b"state");
    b.remove(&ub, slot);
    assert_eq!(b.sync_ok(&docs, &ub).deleted_remote, vec![slot]);
    assert_eq!(a.sync_ok(&desktop, &ua).deleted_local, vec![slot]);
    assert_eq!(a.read(&ua, slot), None);
}

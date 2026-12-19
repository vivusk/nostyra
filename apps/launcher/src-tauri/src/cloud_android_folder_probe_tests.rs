use super::*;
use crate::android_local_folder_account::{probe, release_mode};
use cloud_sync::{CloudError, DocumentTree, ListEntry};
use std::path::Path;

// A provider that allows creating documents but refuses deletion.
struct NoDelete(Arc<FsDocumentTree>);
impl DocumentTree for NoDelete {
    fn label(&self) -> String {
        self.0.label()
    }
    fn list(&self, path: &str, d: Option<Instant>) -> Result<Vec<ListEntry>, CloudError> {
        self.0.list(path, d)
    }
    fn export(
        &self,
        path: &str,
        dest: &Path,
        limit: Option<u64>,
        d: Option<Instant>,
    ) -> Result<u64, CloudError> {
        self.0.export(path, dest, limit, d)
    }
    fn import(&self, path: &str, src: &Path, d: Option<Instant>) -> Result<u64, CloudError> {
        self.0.import(path, src, d)
    }
    fn delete(&self, _: &str, _: bool, _: Option<Instant>) -> Result<(), CloudError> {
        Err(CloudError::AuthExpired)
    }
}
#[test]
fn probe_and_grant_policy() {
    let h = TestHost::new("android");
    let dir = tempfile::tempdir().unwrap();
    let tree = Arc::new(FsDocumentTree::new(dir.path()));
    use crate::android_save_owner::*;
    let _guard = lock_account_mutation();
    let db = storage_db::open_in_memory_database().unwrap();
    let existing = OwnerBinding {
        provider: config_layers::CloudProviderId::LocalFolder,
        id: "id".into(),
        label: "old".into(),
        uri: Some(h.root().to_string_lossy().into_owned()),
    };
    adopt(h.root(), &db, false, existing.clone()).unwrap();
    let updated = OwnerBinding {
        label: "picked".into(),
        uri: Some(dir.path().to_string_lossy().into_owned()),
        ..existing.clone()
    };
    let config = || fs::read(config_layers::global_config_path(h.root())).unwrap();
    let before = config();
    let check = || {
        crate::android_local_folder_account::probe_then_adopt(
            tree.as_ref(),
            Ok(h.root().to_owned()),
            Instant::now() + Duration::from_millis(100),
            || {
                adopt(h.root(), &db, false, updated.clone())
                    .map_err(|e| crate::command_error::CommandError::invalid(e.to_string()))
            },
        )
    };
    for fault in [Fault::Full, Fault::Delay(Duration::from_secs(2))] {
        tree.inject(fault);
        assert!(check().is_err());
        assert_eq!(config(), before);
        assert!(selected(h.root()).unwrap().as_ref() == Some(&existing));
        assert!(owner(h.root()).unwrap().as_ref() == Some(&existing));
        assert!(pending().is_none());
    }
    assert_eq!(check().unwrap(), Adoption::Selected);
    assert_ne!(config(), before);
    assert!(selected(h.root()).unwrap().as_ref() == Some(&updated));
    let root = dir.path().join("nostyra-cloud/v1");
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    probe(
        &NoDelete(tree.clone()),
        h.root(),
        Instant::now() + Duration::from_secs(1),
    )
    .unwrap();
    let entry = fs::read_dir(root).unwrap().next().unwrap().unwrap();
    let name = entry.file_name().into_string().unwrap();
    let hex = name
        .strip_prefix(".probe-")
        .unwrap()
        .strip_suffix(".tmp")
        .unwrap();
    assert_eq!(hex.len(), 16);
    assert!(hex.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(folder(&h, &tree, "id")
        .provider
        .list("")
        .unwrap()
        .is_empty());
}

#[test]
fn abandoned_grant_after_restart_keeps_selected_folder_and_rom_read() {
    use crate::android_save_owner::*;
    let _guard = lock_account_mutation();
    let host = TestHost::new("android");
    let root = host.root();
    let db = storage_db::open_in_memory_database().unwrap();
    let binding = |id: &str| OwnerBinding {
        provider: config_layers::CloudProviderId::LocalFolder,
        id: id.into(),
        label: id.into(),
        uri: Some(root.join(id).to_string_lossy().into_owned()),
    };
    let active = binding("active");
    let abandoned = binding("abandoned");
    assert_eq!(
        adopt(root, &db, false, active.clone()).unwrap(),
        Adoption::Selected
    );
    assert_eq!(
        adopt(root, &db, false, abandoned.clone()).unwrap(),
        Adoption::NeedsConfirmation
    );
    let uri = abandoned.uri.unwrap();
    assert_eq!(release_mode(root, &uri, false), Some(false));
    clear_pending(); // process restart
    assert_eq!(release_mode(root, &uri, true), Some(true));
    let selected_uri = active.uri.unwrap();
    assert_eq!(release_mode(root, &selected_uri, false), None);
    clear_selected(root).unwrap();
    assert_eq!(release_mode(root, &selected_uri, false), Some(false));
}

#[test]
fn exit_does_not_wait_for_grant_check_or_push_after_switch() {
    use crate::android_save_owner::*;
    let _guard = lock_account_mutation();
    let host = TestHost::new("android");
    let root = host.root();
    let db = storage_db::open_in_memory_database().unwrap();
    let active = OwnerBinding {
        provider: config_layers::CloudProviderId::LocalFolder,
        id: "active".into(),
        label: "active".into(),
        uri: Some(root.to_string_lossy().into_owned()),
    };
    adopt(root, &db, false, active.clone()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let account = folder(&host, &Arc::new(FsDocumentTree::new(dir.path())), "active");
    let (tx, rx) = std::sync::mpsc::channel();
    let (resume, delay) = std::sync::mpsc::channel();
    let start = Instant::now();
    crate::cloud_app_host::defer_push(root.to_owned(), active, move |current| {
        tx.send(current(&account)).unwrap();
        delay.recv_timeout(Duration::from_secs(3)).unwrap();
        tx.send(current(&account)).unwrap();
    });
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
    clear_selected(root).unwrap();
    resume.send(()).unwrap();
    assert!(!rx.recv_timeout(Duration::from_secs(2)).unwrap());
}

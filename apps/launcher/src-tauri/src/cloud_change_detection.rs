//! Which units need a sync: changed in the cloud (`index.json` generation ≠ this
//! account's base generation, or a repair flag) or changed on this PC (stat-only
//! snapshot vs the base; only files whose size / mtime moved are hashed).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cloud_sync::{
    read_index, scope_maps, snapshot_local_dir, BaseManifest, BaseManifestStore, CloudError,
    CloudIndex, SyncScope, SyncUnit,
};

use crate::cloud_provider_factory::CloudAccount;

/// Keys of units changed in the cloud (index generation ≠ base generation, repair
/// flags) or on this PC (in-scope files differ from the base), with the index
/// snapshot so the pass can reuse its repair information.
pub fn changed_or_dirty(
    account: &CloudAccount,
    data_root: &Path,
    scope: SyncScope,
    units: &BTreeMap<String, (SyncUnit, Vec<i64>)>,
) -> Result<(CloudIndex, BTreeSet<String>), CloudError> {
    let (index, _) = read_index(account.provider.as_ref())?;
    let bases = BaseManifestStore::new(data_root, &account.account_key);
    let waits_for_blobs = account.provider.late_blob_policy().is_some();
    let mut keys = BTreeSet::new();
    for (key, (unit, _)) in units {
        let base = bases.load(unit).ok().flatten();
        let base_generation = base.as_ref().map(|base| base.manifest.generation);
        let remote_changed = index
            .units
            .get(key)
            .is_some_and(|entry| entry.needs_sync(base_generation));
        // A game job can see the manifest before either the index or its blobs.
        if remote_changed || (waits_for_blobs && bases.late_blob_path(unit).exists()) {
            keys.insert(key.clone());
            continue;
        }
        #[cfg(any(target_os = "android", test))]
        let pending_android_save = scope.android
            && (crate::android_account_saves::has_snapshot(data_root, &account.account_key, unit)
                || checkpoint_pending(data_root, unit, &account.account_key));
        #[cfg(not(any(target_os = "android", test)))]
        let pending_android_save = false;
        if pending_android_save || local_dirty(unit, base.as_ref(), &scope) {
            keys.insert(key.clone());
        }
    }
    Ok((index, keys))
}

#[cfg(any(target_os = "android", test))]
fn checkpoint_pending(data_root: &Path, unit: &SyncUnit, account: &str) -> bool {
    let SyncUnit::Game {
        system,
        content_sha1,
        ..
    } = unit
    else {
        return false;
    };
    let journal =
        crate::android_account_saves::checkpoint_dir(data_root, system, content_sha1, account);
    ["pending", "needs-resave", "committed"]
        .iter()
        .any(|name| journal.join(name).exists())
}

/// Whether the unit's in-scope local files differ from its base (no base: any
/// in-scope file). Unreadable folder = dirty (the sync reports the error).
pub fn local_dirty(unit: &SyncUnit, base: Option<&BaseManifest>, scope: &SyncScope) -> bool {
    let scope = &crate::cloud_provider_factory::scope_for_unit(*scope, unit);
    let Ok(snapshot) = snapshot_local_dir(unit.local_dir(), base, scope) else {
        return true;
    };
    let maps = scope_maps(&snapshot, base, None, scope);
    match base {
        Some(_) => maps.local != maps.base,
        None => !maps.local.is_empty(),
    }
}

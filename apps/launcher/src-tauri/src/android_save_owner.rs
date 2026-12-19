//! Offline ownership of Android saves, independent of sign-in or folder access.
use crate::{android_account_saves as saves, app_state::lock};
use cloud_sync::{account_key, CloudError};
use config_layers::{global_config_path, set_layer_values, CloudProviderId, Value};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, MutexGuard,
    },
};
use storage_db::Connection;

static ACCOUNT_MUTATION: Mutex<()> = Mutex::new(());
static PENDING_ACCOUNT: Mutex<Option<OwnerBinding>> = Mutex::new(None);
static SWITCH_ACTIVE: AtomicBool = AtomicBool::new(false);
static RECOVERY_LOCK: Mutex<()> = Mutex::new(());
pub fn lock_account_mutation() -> MutexGuard<'static, ()> {
    lock(&ACCOUNT_MUTATION)
}

pub struct AccountChangeGuard<'a>(&'a crate::cloud_sync_state::CloudSyncState);
impl<'a> AccountChangeGuard<'a> {
    pub fn begin(cloud: &'a crate::cloud_sync_state::CloudSyncState) -> Self {
        let _job = cloud.lock_job();
        cloud.account_changing.store(true, Ordering::SeqCst);
        Self(cloud)
    }
}
impl Drop for AccountChangeGuard<'_> {
    fn drop(&mut self) {
        self.0.account_changing.store(false, Ordering::SeqCst);
        self.0.job_changed.notify_all();
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OwnerBinding {
    #[serde(default = "legacy_provider")]
    pub provider: CloudProviderId,
    pub id: String,
    #[serde(rename = "email", alias = "label")]
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
}
fn legacy_provider() -> CloudProviderId {
    CloudProviderId::GoogleDrive
}
impl OwnerBinding {
    pub fn key(&self) -> String {
        account_key(self.provider.as_str(), &self.id)
    }
}
pub fn owner(root: &Path) -> Result<Option<OwnerBinding>, CloudError> {
    load_binding(&owner_path(root))
}
pub fn selected(root: &Path) -> Result<Option<OwnerBinding>, CloudError> {
    load_binding(&account_path(root))
}
pub fn owner_key(root: &Path) -> Result<Option<String>, CloudError> {
    recover_switch(root)?;
    Ok(owner(root)?.map(|binding| binding.key()))
}
pub fn pending() -> Option<OwnerBinding> {
    lock(&PENDING_ACCOUNT).clone()
}
pub fn clear_pending() {
    *lock(&PENDING_ACCOUNT) = None;
}
fn account_path(root: &Path) -> std::path::PathBuf {
    root.join("cloud/android-account.json")
}
fn owner_path(root: &Path) -> std::path::PathBuf {
    root.join("cloud/android-owner.json")
}

fn load_binding(path: &Path) -> Result<Option<OwnerBinding>, CloudError> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| CloudError::AuthExpired),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(CloudError::AuthExpired),
    }
}

fn store_binding(path: &Path, binding: &OwnerBinding) -> Result<(), CloudError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|_| CloudError::AuthExpired)?;
    }
    let bytes = serde_json::to_vec(binding).map_err(|_| CloudError::AuthExpired)?;
    config_layers::write_atomically(path, &bytes).map_err(|_| CloudError::AuthExpired)?;
    let parent = path.parent().ok_or(CloudError::AuthExpired)?;
    crate::android_save_checkpoint::sync_dir(parent).map_err(|_| CloudError::AuthExpired)
}

fn select_in_config(root: &Path, binding: &OwnerBinding) -> Result<(), CloudError> {
    let uri = match binding.provider {
        CloudProviderId::LocalFolder => Some(Value::from(
            binding.uri.as_deref().ok_or(CloudError::AuthExpired)?,
        )),
        _ => None,
    };
    set_layer_values(
        &global_config_path(root),
        &[
            (
                "cloud.provider",
                Some(Value::from(binding.provider.as_str())),
            ),
            ("cloud.local_folder", uri),
        ],
    )
    .map_err(|_| CloudError::AuthExpired)
}

fn store_selected(root: &Path, binding: &OwnerBinding) -> Result<(), CloudError> {
    store_binding(&account_path(root), binding)?;
    select_in_config(root, binding)
}

pub fn recover_switch(root: &Path) -> Result<(), CloudError> {
    let _guard = lock(&RECOVERY_LOCK);
    if SWITCH_ACTIVE.load(Ordering::SeqCst) {
        return Err(CloudError::Offline);
    }
    let Some(journal) = saves::read_switch(root).map_err(|_| CloudError::AuthExpired)? else {
        return Ok(());
    };
    let binding = owner(root)?.ok_or(CloudError::AuthExpired)?;
    let key = binding.key();
    if key == journal.next && journal.prepared {
        store_selected(root, &binding)?;
    }
    saves::recover_switch(root, &key).map_err(|_| CloudError::AuthExpired)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Adoption {
    Selected,
    NeedsConfirmation,
}

/// Called with account mutations serialized and the session locked.
pub fn adopt(
    root: &Path,
    db: &Connection,
    session_active: bool,
    binding: OwnerBinding,
) -> Result<Adoption, CloudError> {
    clear_pending();
    if binding.provider == CloudProviderId::LocalFolder
        && binding.uri.as_deref().is_none_or(str::is_empty)
    {
        return Err(CloudError::AuthExpired);
    }
    match owner_key(root)? {
        None => {
            if session_active {
                return Err(CloudError::Other(
                    "Close the game before connecting cloud saves.".into(),
                ));
            }
            saves::adopt_local_saves(root, &binding.key(), db).map_err(|error| {
                CloudError::Other(format!("Cannot preserve local saves: {error}"))
            })?;
            store_binding(&owner_path(root), &binding)?;
        }
        Some(key) if key != binding.key() => {
            *lock(&PENDING_ACCOUNT) = Some(binding);
            return Ok(Adoption::NeedsConfirmation);
        }
        Some(_) => {}
    }
    store_selected(root, &binding)?;
    Ok(Adoption::Selected)
}

/// Only after revalidating the pending destination with account mutations locked.
pub fn confirm_switch(root: &Path, db: &Connection) -> Result<OwnerBinding, CloudError> {
    let binding = pending().ok_or(CloudError::AuthExpired)?;
    let previous = owner_key(root)?.ok_or(CloudError::AuthExpired)?;
    // A retry may just have rolled forward a switch that failed after writing the owner.
    let next = binding.key();
    if previous == next {
        clear_pending();
        return Ok(binding);
    }
    struct ActiveSwitch;
    impl Drop for ActiveSwitch {
        fn drop(&mut self) {
            SWITCH_ACTIVE.store(false, Ordering::SeqCst);
        }
    }
    let recovery = lock(&RECOVERY_LOCK);
    SWITCH_ACTIVE.store(true, Ordering::SeqCst);
    let _active_switch = ActiveSwitch;
    drop(recovery);
    saves::begin_switch(root, &previous, &next)
        .map_err(|_| CloudError::Other("Cannot prepare account switch".into()))?;
    saves::stage_library(root, &previous, db).map_err(|_| {
        CloudError::Other("Cannot preserve local saves before switching account".into())
    })?;
    saves::mark_prepared(root).map_err(|_| CloudError::AuthExpired)?;
    store_binding(&owner_path(root), &binding)?;
    store_selected(root, &binding)?;
    saves::recover_switch(root, &next).map_err(|_| CloudError::AuthExpired)?;

    clear_pending();
    Ok(binding)
}

pub fn clear_selected(root: &Path) -> io::Result<()> {
    recover_switch(root).map_err(io::Error::other)?;
    clear_pending();
    match std::fs::remove_file(account_path(root)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[path = "android_save_owner_tests.rs"]
mod tests;

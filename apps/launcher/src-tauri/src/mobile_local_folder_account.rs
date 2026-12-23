//! Sync only through the persisted tree, keeping private saves and journals app-local.
#[cfg(mobile)]
use crate::{
    cloud_provider_factory::{cached_folder, AccountState},
    cloud_sync_state::CloudSyncState,
};
use cloud_sync::{providers::local_folder_provider::LOCAL_FOLDER_SUBDIR, CloudError, DocumentTree};
#[cfg(mobile)]
use config_layers::CloudProviderId;
use std::{
    hash::{BuildHasher, RandomState},
    path::Path,
    time::Instant,
};

#[cfg(mobile)]
pub use mobile::*;

pub(crate) fn probe_then_adopt<T>(
    tree: &dyn DocumentTree,
    scratch: Result<std::path::PathBuf, CloudError>,
    deadline: Instant,
    adopt: impl FnOnce() -> crate::command_error::CommandResult<T>,
) -> crate::command_error::CommandResult<T> {
    scratch
        .and_then(|dir| probe(tree, &dir, deadline))
        .map_err(|_| {
            crate::command_error::CommandError::invalid(
                "Nostyra cannot write to this folder. Choose another folder.",
            )
        })?;
    adopt()
}

pub(crate) fn probe(
    tree: &dyn DocumentTree,
    scratch: &Path,
    deadline: Instant,
) -> Result<(), CloudError> {
    let nonce = RandomState::new().hash_one(());
    let name = format!(".probe-{nonce:016x}.tmp");
    let path = format!("{}/{name}", LOCAL_FOLDER_SUBDIR.join("/"));
    let source = scratch.join(name);
    let bytes = b"test";
    std::fs::create_dir_all(scratch)
        .and_then(|_| std::fs::write(&source, bytes))
        .map_err(|_| CloudError::Other("Cannot create a temporary sync file.".into()))?;
    let result = tree.import(&path, &source, Some(deadline));
    let _ = std::fs::remove_file(source);
    if result? != bytes.len() as u64 {
        return Err(CloudError::Other("Incomplete write to sync folder.".into()));
    }
    if tree.delete(&path, false, Some(deadline)).is_err() {
        tracing::debug!(target:"cloud_sync","could not remove folder write probe");
    }
    Ok(())
}

/// Do not drop access to the selected tree or a ROM library.
pub(crate) fn release_mode(root: &Path, uri: &str, library: bool) -> Option<bool> {
    let active = crate::mobile_save_owner::selected(root)
        .ok()?
        .and_then(|b| b.uri);
    (active.as_deref() != Some(uri)).then_some(library)
}

#[cfg(mobile)]
mod mobile {
    use super::*;
    #[cfg(target_os = "android")]
    use crate::android_sync_tree::{self as tree, AndroidSyncTree as MobileSyncTree};
    #[cfg(target_os = "ios")]
    use crate::ios_sync_tree::{self as tree, IosSyncTree as MobileSyncTree};
    use crate::{
        app_events::{emit, CLOUD_STATUS_CHANGED},
        app_state::{lock, AppState},
        cloud_provider_factory::{document_folder_account, forget},
        cloud_sync_state::CloudStatus,
        command_error::{CommandError, CommandResult},
        commands::{
            blocking::run_blocking,
            cloud_commands::{current_status, CloudStatusView},
        },
        mobile_save_owner as saves,
    };
    use std::{
        sync::{Arc, OnceLock},
        time::Duration,
    };
    use tauri::{AppHandle, Manager};
    static APP: OnceLock<AppHandle> = OnceLock::new();
    pub fn set_app(app: &AppHandle) {
        let _ = APP.set(app.clone());
    }
    fn scratch(app: &AppHandle) -> Result<std::path::PathBuf, CloudError> {
        app.path()
            .app_cache_dir()
            .map(|dir| dir.join("sync-tree"))
            .map_err(|_| CloudError::Other("Cannot open sync cache.".into()))
    }
    const LOST: &str = "Nostyra can no longer access the sync folder. Choose it again.";
    const DOWNLOADING: &str =
        "This folder is still downloading from iCloud. Check your connection, then choose it again.";
    /// Why a folder check failed, logged without the folder name or path.
    fn denied(check: &Result<crate::mobile_sync_tree_replies::Grant, CloudError>) -> &'static str {
        match check {
            Ok(grant) if grant.downloading => {
                tracing::warn!(target: "cloud_sync", "sync folder marker is not downloaded yet");
                DOWNLOADING
            }
            Ok(grant) => {
                tracing::warn!(target: "cloud_sync", granted = grant.granted, "sync folder check refused");
                LOST
            }
            Err(error) => {
                tracing::warn!(target: "cloud_sync", %error, "sync folder check failed");
                LOST
            }
        }
    }
    fn check_tree(
        app: &AppHandle,
        uri: &str,
        _selected: Option<&saves::OwnerBinding>,
    ) -> Result<crate::mobile_sync_tree_replies::Grant, CloudError> {
        #[cfg(target_os = "ios")]
        {
            let identity = _selected
                .filter(|binding| {
                    binding.provider == CloudProviderId::LocalFolder
                        && binding.uri.as_deref() == Some(uri)
                })
                .map(|binding| binding.id.as_str());
            tree::check(app, uri, identity)
        }
        #[cfg(target_os = "android")]
        tree::check(app, uri)
    }

    pub fn account(root: &Path, cloud: &CloudSyncState, uri: &str, refresh: bool) -> AccountState {
        let Some(app) = APP.get() else {
            return AccountState::NeedsSignIn(LOST);
        };
        if saves::recover_switch(root).is_err() {
            return forget(
                cloud,
                AccountState::NeedsSignIn("Finish switching accounts before syncing."),
            );
        }
        let binding = match saves::selected(root) {
            Ok(Some(b))
                if b.provider == CloudProviderId::LocalFolder && b.uri.as_deref() == Some(uri) =>
            {
                b
            }
            _ => return forget(cloud, AccountState::NeedsSignIn(LOST)),
        };
        if !matches!(saves::owner(root),Ok(Some(o)) if o.key()==binding.key()) {
            return forget(
                cloud,
                AccountState::NeedsSignIn("Finish switching accounts before syncing."),
            );
        }
        if refresh {
            let check = check_tree(app, uri, Some(&binding));
            if !matches!(&check, Ok(g) if g.granted && g.identity == binding.id) {
                return forget(cloud, AccountState::NeedsSignIn(denied(&check)));
            }
        }
        cached_folder(cloud, &binding.id, uri, || {
            if !refresh {
                return Err(CloudError::AuthExpired);
            }
            let tree = MobileSyncTree {
                app: app.clone(),
                uri: uri.into(),
                label: binding.label,
            };
            let mut account =
                document_folder_account(Arc::new(tree), &binding.id, root, &scratch(app)?)?;
            account.provider = Arc::new(cloud_sync::providers::timed_provider::TimedProvider::new(
                account.provider,
            ));
            Ok(account)
        })
    }

    // Android retains grants across process death, whereas confirmation is in
    // memory. Sweep once before the first picker so new picks are never swept.
    pub fn recover_grants(app: &AppHandle) {
        use std::sync::atomic::{AtomicBool, Ordering};

        static DONE: AtomicBool = AtomicBool::new(false);
        static ATTEMPTED: AtomicBool = AtomicBool::new(false);
        let _guard = saves::lock_account_mutation();
        if DONE.load(Ordering::Relaxed) {
            return;
        }
        let first = !ATTEMPTED.swap(true, Ordering::Relaxed);
        let state = app.state::<AppState>();
        if saves::recover_switch(&state.paths.data_root).is_err() {
            return;
        }

        #[cfg(target_os = "ios")]
        let tokens_recovered =
            match crate::ios_drive_auth::recover_tokens(app, &state.paths.data_root) {
                Ok(()) => true,
                Err(_) => {
                    tracing::warn!(target: "cloud_sync", "Drive Keychain cleanup will be retried");
                    false
                }
            };
        #[cfg(target_os = "android")]
        let tokens_recovered = true;

        if first {
            if let Ok(uris) = tree::persisted(app) {
                for uri in uris {
                    release_if_unused(app, &state, Some(uri));
                }
            }
        }
        if tokens_recovered {
            DONE.store(true, Ordering::Relaxed);
        }
    }

    pub fn release_if_unused(app: &AppHandle, state: &AppState, previous: Option<String>) {
        let Some(uri) = previous else { return };
        let library = storage_db::list_library_folders(&state.db())
            .map_or(true, |folders| folders.iter().any(|f| f.path == uri));
        if let Some(keep) = release_mode(&state.paths.data_root, &uri, library) {
            if tree::release(app, &uri, keep).is_err() {
                tracing::debug!(target:"cloud_sync","folder permission release failed");
            }
        }
    }

    pub fn confirm_pending(app: &AppHandle, state: &AppState) -> Result<(), CloudError> {
        let Some(binding) = saves::pending().filter(|b| b.provider == CloudProviderId::LocalFolder)
        else {
            #[cfg(target_os = "android")]
            return crate::android_drive_auth::confirm_change(app, state);
            #[cfg(target_os = "ios")]
            return crate::ios_drive_auth::confirm_change(app, state);
        };
        let uri = binding.uri.ok_or(CloudError::AuthExpired)?;
        let check = check_tree(app, &uri, None);
        if !matches!(&check, Ok(g) if g.granted && g.identity == binding.id) {
            return Err(CloudError::Other(denied(&check).into()));
        }
        saves::confirm_switch(&state.paths.data_root, &state.db())?;
        Ok(())
    }
    fn choose(
        app: &AppHandle,
        state: &AppState,
        uri: &str,
        selected: Option<&saves::OwnerBinding>,
    ) -> CommandResult<()> {
        if lock(&state.session).is_some() {
            return Err(CommandError::new(
                "busy",
                "Close the game before switching accounts.",
            ));
        }
        let grant = match check_tree(app, uri, selected) {
            Ok(grant) if grant.granted => grant,
            check => return Err(CommandError::invalid(denied(&check))),
        };
        let tree = MobileSyncTree {
            app: app.clone(),
            uri: uri.into(),
            label: grant.label.clone(),
        };
        probe_then_adopt(
            &tree,
            scratch(app),
            Instant::now() + Duration::from_secs(15),
            || {
                let binding = saves::OwnerBinding {
                    provider: CloudProviderId::LocalFolder,
                    id: grant.identity,
                    label: grant.label.clone(),
                    uri: Some(uri.into()),
                };
                let session = lock(&state.session);
                if session.is_some() {
                    return Err(CommandError::new(
                        "busy",
                        "Close the game before switching accounts.",
                    ));
                }
                match saves::adopt(&state.paths.data_root, &state.db(), false, binding)
                    .map_err(|e| CommandError::new("cloud_sign_in", e.to_string()))?
                {
                    saves::Adoption::Selected => Ok(()),
                    saves::Adoption::NeedsConfirmation => Err(CommandError::new(
                        "cloud_account_confirmation",
                        format!("Use {} for this device's saves?", grant.label),
                    )),
                }
            },
        )
    }
    pub async fn set_local_folder_command(
        app: AppHandle,
        uri: String,
    ) -> CommandResult<CloudStatusView> {
        run_blocking(move || {
            let _mutation = saves::lock_account_mutation();
            let state = app.state::<AppState>();
            let _change = saves::AccountChangeGuard::begin(&state.cloud);
            state.cloud.stop_running();
            let old = saves::selected(&state.paths.data_root).ok().flatten();
            let pending = saves::pending();
            #[cfg(target_os = "ios")]
            if let Some(binding) = pending.as_ref().filter(|b| b.provider == CloudProviderId::GoogleDrive) {
                if let Err(error) = crate::ios_drive_auth::clear_token_if_unused(
                    &app,
                    &state.paths.data_root,
                    &binding.id,
                ) {
                    release_if_unused(&app, &state, Some(uri));
                    return Err(CommandError::new("storage", error.to_string()));
                }
            }
            saves::clear_pending();
            let pending_uri = pending.as_ref().and_then(|b| b.uri.clone());
            if pending_uri.as_deref() != Some(uri.as_str()) {
                release_if_unused(&app, &state, pending_uri);
            }
            let result = if state.cloud.wait_for_no_job(Duration::from_secs(15)) {
                choose(&app, &state, &uri, old.as_ref())
            } else {
                Err(CommandError::new(
                    "busy",
                    "Wait for the current cloud sync to stop.",
                ))
            };
            if result.is_err() && saves::pending().is_none() {
                release_if_unused(&app, &state, Some(uri));
            }
            result?;
            release_if_unused(&app, &state, old.as_ref().and_then(|b| b.uri.clone()));
            #[cfg(target_os = "ios")]
            if crate::ios_drive_auth::recover_tokens(&app, &state.paths.data_root).is_err() {
                tracing::warn!(target: "cloud_sync", "Drive Keychain cleanup deferred until next launch");
            }
            *lock(&state.cloud.account) = None;
            *state.cloud.status() = CloudStatus::default();
            emit(&app, CLOUD_STATUS_CHANGED, serde_json::json!({}));
            Ok(current_status(&state))
        })
        .await
    }
}

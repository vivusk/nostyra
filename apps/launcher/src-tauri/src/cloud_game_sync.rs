//! Runs unit syncs inside a claimed job and turns their outcomes into what the UI
//! sees ([`SyncGameResult`]). No Tauri types: the launcher state is reached through
//! [`CloudHost`] (the app handle in production, a plain struct in tests).

use std::path::Path;
use std::sync::Mutex;

use cloud_sync::{
    sync_unit, BaseManifestStore, CloudError, DeviceIdentity, SyncContext, SyncOptions,
    SyncOutcome, SyncScope, SyncUnit, SyncUnitError,
};

use crate::app_state::ActiveSession;
use crate::cloud_job_guard::{JobGuard, UnitRefused};
use crate::cloud_provider_factory::CloudAccount;
use crate::cloud_sync_state::CloudSyncState;

/// The launcher state a cloud job needs.
pub struct CloudCtx<'a> {
    pub data_root: &'a Path,
    pub session: &'a Mutex<Option<ActiveSession>>,
    pub cloud: &'a CloudSyncState,
}

/// Owner of the launcher state that worker threads can carry (`AppHandle`).
pub trait CloudHost: Clone + Send + Sync + 'static {
    fn ctx(&self) -> CloudCtx<'_>;
    /// Whether a queued unit still belongs to a game in the library.
    fn unit_is_current(&self, game_ids: &[i64], unit: &SyncUnit, account: &str) -> bool;
    /// A status / progress event for the UI (no-op in tests).
    fn notify(&self, event: &str, payload: serde_json::Value);
}

/// What one unit sync ended with.
#[derive(Debug)]
pub enum UnitResult {
    Done(SyncOutcome),
    /// Held by a running game: skipped, synced after the session.
    InUse,
    /// The job was stopped before this unit.
    Stopped,
    Failed(SyncUnitError),
}

/// Syncs `units` one after the other inside `guard`'s job.
pub fn sync_units(
    ctx: &CloudCtx<'_>,
    guard: &JobGuard<'_>,
    account: &CloudAccount,
    scope: SyncScope,
    units: &[SyncUnit],
    options: SyncOptions,
    unit_is_current: impl Fn(&SyncUnit) -> bool,
) -> Vec<UnitResult> {
    let device = match DeviceIdentity::load_or_create(ctx.data_root) {
        Ok(device) => device,
        Err(err) => {
            tracing::warn!(target: "cloud_sync", "no device identity: {err}");
            let error = CloudError::Other(format!("device identity: {err}"));
            return units
                .iter()
                .map(|_| UnitResult::Failed(SyncUnitError::Cloud(error.clone())))
                .collect();
        }
    };
    let bases = BaseManifestStore::new(ctx.data_root, &account.account_key);
    let mut results = Vec::with_capacity(units.len());
    for unit in units {
        let scope = crate::cloud_provider_factory::scope_for_unit(scope, unit);
        let key = unit.key();
        let progress = match guard.enter_unit(ctx.session, &key) {
            Ok(progress) => progress,
            Err(UnitRefused::InUse) => {
                tracing::info!(target: "cloud_sync", unit = %key, "skipped: in use by a running game");
                results.push(UnitResult::InUse);
                continue;
            }
            Err(UnitRefused::Stopped) => {
                results.push(UnitResult::Stopped);
                continue;
            }
        };
        // Check after claiming the unit so Delete can't run between the lookup
        // and the sync. A queued job must not restore a deleted game's saves.
        if !unit_is_current(unit) {
            guard.leave_unit();
            results.push(UnitResult::Stopped);
            continue;
        }
        #[cfg(mobile)]
        {
            let config = crate::cloud_provider_factory::cloud_config(ctx.data_root);
            #[cfg(target_os = "ios")]
            let current =
                crate::cloud_provider_factory::current_account(ctx.data_root, ctx.cloud, &config);
            #[cfg(target_os = "android")]
            let current = if config.provider == config_layers::CloudProviderId::LocalFolder {
                crate::mobile_local_folder_account::account(
                    ctx.data_root,
                    ctx.cloud,
                    &config.local_folder,
                    false,
                )
            } else {
                crate::cloud_provider_factory::current_account(ctx.data_root, ctx.cloud, &config)
            };
            if !matches!(current, crate::cloud_provider_factory::AccountState::Ready(ref active) if active.account_key == account.account_key)
            {
                guard.leave_unit();
                results.push(UnitResult::Stopped);
                continue;
            }
        }
        #[cfg(any(mobile, test))]
        if scope.android {
            if let Err(error) =
                crate::mobile_account_saves::restore(ctx.data_root, &account.account_key, unit)
            {
                guard.leave_unit();
                results.push(UnitResult::Failed(SyncUnitError::Cloud(CloudError::Other(
                    format!("Cannot restore account save: {error}"),
                ))));
                continue;
            }
            if let SyncUnit::Game {
                system,
                content_sha1,
                ..
            } = unit
            {
                let journal = crate::mobile_account_saves::checkpoint_dir(
                    ctx.data_root,
                    system,
                    content_sha1,
                    &account.account_key,
                );
                if let Err(error) =
                    crate::mobile_save_checkpoint::recover(unit.local_dir(), &journal)
                {
                    guard.leave_unit();
                    results.push(UnitResult::Failed(SyncUnitError::Cloud(CloudError::Other(
                        format!("Cannot recover interrupted save: {error}"),
                    ))));
                    continue;
                }
                if journal.join("pending").exists() || journal.join("needs-resave").exists() {
                    guard.leave_unit();
                    results.push(UnitResult::Failed(SyncUnitError::Cloud(CloudError::Other(
                        "Save was interrupted. Play and save again before syncing.".into(),
                    ))));
                    continue;
                }
            }
        }
        let sync = SyncContext {
            provider: account.provider.as_ref(),
            data_root: ctx.data_root,
            bases: &bases,
            device: &device,
            scope,
            progress: &progress,
        };
        let result = sync_unit(&sync, unit, options);
        if scope.android && matches!(result, Err(SyncUnitError::Cloud(CloudError::AuthExpired))) {
            crate::cloud_provider_factory::check_provider(ctx.cloud, account, true);
        }
        guard.leave_unit();
        results.push(match result {
            Ok(outcome) => UnitResult::Done(outcome),
            Err(err) => {
                tracing::warn!(target: "cloud_sync", unit = %key, error = %err, "unit not synced");
                UnitResult::Failed(err)
            }
        });
    }
    results
}

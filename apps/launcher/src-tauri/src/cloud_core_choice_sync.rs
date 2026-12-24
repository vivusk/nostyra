//! Syncs the core chosen for each system (`<data>/config/core-choices/`): one unit of its
//! own that belongs to no game. A library pass takes it along when it changed; after a choice
//! in Settings it is sent at once by a background job. Two devices that changed the same
//! system never ask the user: the last change wins ([`ConflictRule::NewerWins`]).
//!
//! Nothing here writes a choice: a core this device cannot use stays in its file, and the
//! default core plays (`commands::core_resolution`).

use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use cloud_sync::{ConflictRule, SyncOptions, SyncUnit};

use crate::app_events::CORE_CHOICES_CHANGED;
use crate::app_state::lock;
use crate::cloud_game_sync::{CloudCtx, CloudHost, UnitResult};
use crate::cloud_provider_factory::{
    cloud_config, current_account, sync_scope, AccountState, CloudAccount,
};
use crate::cloud_sync_jobs::{sync_unit_yielding, BACKGROUND_CLAIM_WAIT};
use crate::cloud_sync_state::JobKind;
use crate::cloud_unit_guard::clear_units_for_play;

/// `options` with the conflict rule of `unit`: only the core choices settle themselves.
pub fn options_for_unit(options: SyncOptions, unit: &SyncUnit) -> SyncOptions {
    if unit.is_core_choices() {
        options.with_conflict_rule(ConflictRule::NewerWins)
    } else {
        options
    }
}

/// Runs `write` (a new choice) while no cloud job works on the choices: a running transfer
/// is cancelled, so a file downloaded before the user's click cannot replace the new choice.
pub fn while_choices_are_idle<T>(ctx: &CloudCtx<'_>, write: impl FnOnce() -> T) -> T {
    // The session lock keeps a job from starting on the unit (lock order session → job).
    let _session = lock(ctx.session);
    let key = SyncUnit::core_choices(ctx.data_root).key();
    clear_units_for_play(ctx.cloud, &BTreeSet::from([key]));
    write()
}

/// Whether `account` is still the one this device syncs with.
pub fn choices_belong_to(ctx: &CloudCtx<'_>, account: &str) -> bool {
    // On mobile `sync_units` has just checked the account of every unit.
    cfg!(mobile)
        || matches!(
            current_account(ctx.data_root, ctx.cloud, &cloud_config(ctx.data_root)),
            AccountState::Ready(current) if current.account_key == account
        )
}

/// Tells the UI when syncing `unit` changed choices here. A failed sync may have replaced
/// files before it failed.
pub fn notify_if_changed(host: &impl CloudHost, unit: &SyncUnit, result: Option<&UnitResult>) {
    let changed = match result {
        Some(UnitResult::Done(outcome)) => {
            !outcome.pulled.is_empty() || !outcome.deleted_local.is_empty()
        }
        Some(UnitResult::Failed(_)) => true,
        Some(UnitResult::InUse | UnitResult::Stopped) | None => false,
    };
    if unit.is_core_choices() && changed {
        host.notify(CORE_CHOICES_CHANGED, serde_json::json!({}));
    }
}

/// Sends a choice just stored, on its own thread. Whatever goes wrong, the file still
/// differs from the base, so the next library pass sends it.
pub fn spawn_sync_after_choice<H: CloudHost>(host: H) {
    let spawned = std::thread::Builder::new()
        .name("cloud-core-choice".into())
        .spawn(move || sync_if_signed_in(&host));
    if let Err(err) = spawned {
        tracing::warn!(target: "cloud_sync", %err, "cannot start the core choice sync");
    }
}

/// [`sync_core_choices`] with the account in use; nothing when sync is off or signed out.
pub(crate) fn sync_if_signed_in(host: &impl CloudHost) -> Option<UnitResult> {
    let ctx = host.ctx();
    match current_account(ctx.data_root, ctx.cloud, &cloud_config(ctx.data_root)) {
        AccountState::Ready(account) => sync_core_choices(host, &account),
        _ => None,
    }
}

/// Syncs the core choices in a job of their own (blocking). `None`: no job slot.
pub(crate) fn sync_core_choices(
    host: &impl CloudHost,
    account: &CloudAccount,
) -> Option<UnitResult> {
    let ctx = host.ctx();
    let unit = SyncUnit::core_choices(ctx.data_root);
    let scope = sync_scope(&cloud_config(ctx.data_root));
    let deadline = Instant::now() + BACKGROUND_CLAIM_WAIT;
    let stop = Arc::new(AtomicBool::new(false));
    let guard = ctx.cloud.claim(JobKind::Push, deadline, stop)?;
    let started = Instant::now();
    let options = SyncOptions::both();
    let result = sync_unit_yielding(&ctx, &guard, account, scope, &unit, options, |unit| {
        host.unit_is_current(&[], unit, &account.account_key)
    });
    account.provider.log_job(started.elapsed());
    drop(guard);
    notify_if_changed(host, &unit, Some(&result));
    Some(result)
}

#[cfg(test)]
#[path = "cloud_core_choice_sync_tests.rs"]
mod tests;

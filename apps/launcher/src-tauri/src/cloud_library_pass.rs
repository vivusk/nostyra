//! Library-wide pass (launcher start, Settings → Sync now, "for all" conflict
//! choice): one `index.json` read finds units changed in the cloud, a stat-only scan
//! (hashes only for files whose size / mtime moved) finds units changed on this PC;
//! only those units are synced, one at a time. Conflicts are collected, not solved.
//! The core choices go along as one more unit that belongs to no game.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cloud_sync::{Choice, SyncOptions, SyncScope, SyncStatus, SyncUnit, SyncUnitError};

use crate::app_events::CLOUD_SYNC_PROGRESS;
use crate::cloud_change_detection::changed_or_dirty;
use crate::cloud_core_choice_sync::notify_if_changed;
use crate::cloud_game_result::{error_kind, ErrorKind};
use crate::cloud_game_sync::{sync_units, CloudHost, UnitResult};
use crate::cloud_provider_factory::CloudAccount;
use crate::cloud_sync_state::JobKind;

/// How long a pass waits for a running job before giving up (next start retries).
const PASS_CLAIM_WAIT: Duration = Duration::from_secs(600);

/// One library game and its units.
#[derive(Debug, Clone)]
pub struct PassGame {
    pub game_id: i64,
    pub units: Vec<SyncUnit>,
}

/// What a pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PassSummary {
    pub synced_units: usize,
    /// Units left for later (offline, in use, stopped, failed).
    pub pending_units: usize,
    /// Games with a unit waiting for the user's choice.
    pub conflict_games: BTreeSet<i64>,
    /// Games whose units all synced (their old conflict / error marks go away).
    pub clean_games: BTreeSet<i64>,
    pub errors: BTreeMap<i64, String>,
    pub offline: bool,
    /// At least one manifest arrived before its blobs.
    pub waiting_for_sync_app: bool,
    pub sign_in_expired: bool,
    /// The pre-claim scan may outlive a folder switch. Validate at publication.
    pub(crate) android_folder_scan_failed: bool,
    /// The job slot could not be taken (another sync ran too long / closing).
    pub not_started: bool,
}

/// What to sync.
pub struct PassRequest {
    pub games: Vec<PassGame>,
    /// Applied to every conflict (bulk "This PC / Cloud for all").
    pub choice: Option<Choice>,
    /// `false`: sync every unit of `games` (no change detection).
    pub only_changed: bool,
}

/// Runs a pass inside its own job (blocking; call from a worker thread).
pub fn run_pass<H: CloudHost>(
    host: &H,
    account: &CloudAccount,
    scope: SyncScope,
    request: PassRequest,
) -> PassSummary {
    let started = Instant::now();
    let summary = run_pass_inner(host, account, scope, request);
    // Include the index scan even when it fails or the claim times out.
    account.provider.log_job(started.elapsed());
    summary
}

fn run_pass_inner<H: CloudHost>(
    host: &H,
    account: &CloudAccount,
    scope: SyncScope,
    request: PassRequest,
) -> PassSummary {
    let ctx = host.ctx();
    let mut summary = PassSummary::default();
    // The change scan (index read + stat scan) runs before the claim: it only reads,
    // and a pre-play pull must not wait behind it (it cannot be cancelled).
    let mut units = unit_owners(&request.games);
    let (index, candidates): (_, Vec<_>) = if request.only_changed {
        let choices = SyncUnit::core_choices(ctx.data_root);
        units.insert(choices.key(), (choices, Vec::new()));
        match changed_or_dirty(account, ctx.data_root, scope, &units) {
            Ok((index, keys)) => (
                Some(index),
                units
                    .into_iter()
                    .filter(|(key, _)| keys.contains(key))
                    .collect(),
            ),
            Err(err) => {
                tracing::warn!(target: "cloud_sync", error = %err, "cloud index unreadable");
                if scope.android && matches!(err, cloud_sync::CloudError::AuthExpired) {
                    summary.sign_in_expired = true;
                }
                summary.android_folder_scan_failed =
                    scope.android && account.provider.late_blob_policy().is_some();
                summary.offline = true;
                return summary;
            }
        }
    } else {
        (None, units.into_iter().collect())
    };
    let stop = Arc::new(AtomicBool::new(false));
    let deadline = Instant::now() + PASS_CLAIM_WAIT;
    let Some(guard) = ctx.cloud.claim(JobKind::Pass, deadline, stop) else {
        summary.not_started = true;
        return summary;
    };
    let options = match request.choice {
        Some(choice) => SyncOptions::both().with_choice(choice),
        None => SyncOptions::both(),
    };
    let total = candidates.len();
    let mut dirty_games: BTreeSet<i64> = BTreeSet::new();
    for (done, (key, (unit, games))) in candidates.into_iter().enumerate() {
        host.notify(
            CLOUD_SYNC_PROGRESS,
            serde_json::json!({ "done": done, "total": total }),
        );
        if summary.offline || !guard.yield_to_play() {
            summary.pending_units += 1;
            continue;
        }
        let known_clean_generation = index
            .as_ref()
            .and_then(|index| index.units.get(&key))
            .filter(|entry| entry.repair.is_empty())
            .map(|entry| entry.generation);
        let options = options.with_index_clean_generation(known_clean_generation);
        let units = std::slice::from_ref(&unit);
        let result = sync_units(&ctx, &guard, account, scope, units, options, |unit| {
            host.unit_is_current(&games, unit, &account.account_key)
        });
        notify_if_changed(host, &unit, result.first());
        match result.first() {
            Some(UnitResult::Done(outcome)) if outcome.status == SyncStatus::NeedsChoice => {
                summary.conflict_games.extend(&games);
                dirty_games.extend(&games);
            }
            Some(UnitResult::Done(outcome))
                if matches!(
                    outcome.status,
                    SyncStatus::RemotePending { .. } | SyncStatus::RemoteInconsistent { .. }
                ) =>
            {
                summary.pending_units += 1;
                dirty_games.extend(&games);
                if matches!(outcome.status, SyncStatus::RemotePending { .. }) {
                    summary.waiting_for_sync_app = true;
                } else {
                    for game in &games {
                        summary.errors.insert(*game, "cloud copy damaged".into());
                    }
                }
            }
            Some(UnitResult::Done(_)) => summary.synced_units += 1,
            // Cancelled for a pre-play pull (not stopped): later units still go.
            Some(UnitResult::Failed(SyncUnitError::Cancelled)) if !guard.stopped() => {
                summary.pending_units += 1;
                dirty_games.extend(&games);
            }
            Some(UnitResult::Failed(err)) => {
                summary.pending_units += 1;
                dirty_games.extend(&games);
                match error_kind(err) {
                    ErrorKind::Offline => summary.offline = true,
                    ErrorKind::SignIn => summary.sign_in_expired = true,
                    ErrorKind::Other => games.iter().for_each(|game| {
                        summary.errors.insert(*game, err.to_string());
                    }),
                }
            }
            Some(UnitResult::InUse | UnitResult::Stopped) | None => {
                summary.pending_units += 1;
                dirty_games.extend(&games);
            }
        }
        if summary.sign_in_expired {
            summary.offline = true; // every other unit would fail the same way
        }
    }
    host.notify(
        CLOUD_SYNC_PROGRESS,
        serde_json::json!({ "done": total, "total": total }),
    );
    summary.clean_games = request
        .games
        .iter()
        .map(|game| game.game_id)
        .filter(|id| !dirty_games.contains(id))
        .collect();
    summary
}

/// Unit key → (unit, games using it); the shared PS2 unit appears once.
fn unit_owners(games: &[PassGame]) -> BTreeMap<String, (SyncUnit, Vec<i64>)> {
    let mut units: BTreeMap<String, (SyncUnit, Vec<i64>)> = BTreeMap::new();
    for game in games {
        for unit in &game.units {
            units
                .entry(unit.key())
                .or_insert_with(|| (unit.clone(), Vec::new()))
                .1
                .push(game.game_id);
        }
    }
    units
}

#[cfg(test)]
#[path = "cloud_library_pass_tests.rs"]
mod tests;

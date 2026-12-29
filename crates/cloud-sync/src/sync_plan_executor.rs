//! Applies a [`crate::SyncPlan`] to one unit safely. Order per attempt:
//! 1. read the remote manifest (+ rev; absent = nothing committed yet);
//! 2. snapshot + plan; conflicts without a choice return **before any write**
//!    (a [`ConflictRule::NewerWins`] unit settles them itself, and of two resume points
//!    the newer one wins);
//! 3. pull: download every pulled file into staging and verify its sha
//!    (`Transferring`, cancellable), then back up + rename into place
//!    (`Applying`, ms-scale, not cancellable) — local data is never modified
//!    without a verified replacement or a backup;
//! 4. push (`Both` only): stage changed files by hard link, upload them as new
//!    immutable blobs, write the manifest last (conditional on the read rev);
//! 5. base, `index.json`, blob GC.
//!
//! A lost manifest race (`RevMismatch`, or blobs vanishing under a moved manifest)
//! restarts the unit once; a second loss ends as `Busy`.

use std::collections::BTreeSet;

use crate::conflict_choice::{apply_choice, apply_newer_wins, ConflictRule};
use crate::disk::Instant;
use crate::local_file_snapshot::{cloud_files_match_base, snapshot_local_dir};
use crate::received_files::ReceivedFiles;
use crate::remote_case_alias_filter::drop_case_aliases;
use crate::resume_point_conflicts::settle_resume_points;
use crate::sync_base_update::next_base;
use crate::sync_outcome::{
    SyncContext, SyncDirection, SyncOptions, SyncOutcome, SyncStatus, SyncUnitError,
};
use crate::sync_progress::SyncPhase;
use crate::sync_remote_state::{cloud_backup_refs, conflict_set, ConflictSet};
use crate::sync_scope::is_state_slot_file;
use crate::sync_staging::UnitStaging;
use crate::sync_unit::SyncUnit;
use crate::three_way_sync_planner::{plan_sync, SyncPlan};
use crate::whole_stick_saves::{has_interrupted_stick_write, leave_out_saves};

/// Restarts allowed after a lost race before the unit ends as `Busy`.
const MAX_RESTARTS: usize = 1;
/// Manifest file name inside a unit folder.
pub const MANIFEST_FILE: &str = "manifest.json";

/// Syncs one unit. Never touches a unit a running game holds: the caller checks.
pub fn sync_unit(
    ctx: &SyncContext<'_>,
    unit: &SyncUnit,
    options: SyncOptions,
) -> Result<SyncOutcome, SyncUnitError> {
    let started = Instant::now();
    let mut outcome = SyncOutcome::default();
    let result = run_with_restart(ctx, unit, options, &mut outcome);
    ctx.progress.set_phase(SyncPhase::Idle);
    let ms = started.elapsed().as_millis();
    let key = unit.key();
    match &result {
        Ok(()) => tracing::info!(
            target: "cloud_sync",
            "{key}: {:?} pushed {} pulled {} deleted {}+{} conflicts {} bytes {} copies {} in {ms} ms",
            outcome.status, outcome.pushed.len(), outcome.pulled.len(),
            outcome.deleted_local.len(), outcome.deleted_remote.len(),
            outcome.conflicts.len(), outcome.bytes, outcome.fallback_copies
        ),
        Err(err) => tracing::warn!(target: "cloud_sync", "{key}: sync failed after {ms} ms: {err}"),
    }
    result.map(|()| outcome)
}

fn run_with_restart(
    ctx: &SyncContext<'_>,
    unit: &SyncUnit,
    options: SyncOptions,
    outcome: &mut SyncOutcome,
) -> Result<(), SyncUnitError> {
    let key = unit.key();
    let mut chosen = None; // conflicts the choice was given for (first attempt)
    let mut attempt = 0;
    // Before play the time is short, and states can be large: the in-game saves come first.
    let mut saves_first = options.direction == SyncDirection::PullOnly && options.choice.is_none();
    while attempt <= MAX_RESTARTS {
        let received = match options.conflict_rule {
            ConflictRule::AskUser => ReceivedFiles::default(),
            ConflictRule::NewerWins => ReceivedFiles::load(ctx.data_root, &key)?,
        };
        let staging = UnitStaging::reset(ctx.data_root, &key)
            .map_err(|err| SyncUnitError::io(ctx.data_root, err))?;
        let mut run = UnitRun {
            ctx,
            unit,
            key: key.clone(),
            prefix: unit.remote_prefix(),
            staging: &staging,
            outcome: &mut *outcome,
            index_clean_generation: options.index_clean_generation.filter(|_| attempt == 0),
            received,
            unclear_saves: BTreeSet::new(),
        };
        let step = run.run(options, attempt == 0, saves_first, &mut chosen);
        if let Err(err) = staging.discard() {
            tracing::warn!(target: "cloud_sync", "{key}: cannot clear staging: {err}");
        }
        match step? {
            Step::Done => return Ok(()),
            Step::Restart => {
                tracing::info!(target: "cloud_sync", "{key}: manifest moved, restarting");
                attempt += 1;
            }
            Step::StatesLeft => {
                saves_first = false;
                outcome.skipped_busy.clear(); // tried again with the states
            }
        }
    }
    outcome.status = SyncStatus::Busy;
    Ok(())
}

/// Takes the downloads of save states out of a plan that has others as well.
fn take_out_states(plan: &mut SyncPlan) -> Vec<String> {
    let (states, saves): (Vec<_>, Vec<_>) = std::mem::take(&mut plan.pull)
        .into_iter()
        .partition(|path| !path.contains('/') && is_state_slot_file(path));
    if saves.is_empty() {
        plan.pull = states;
        return Vec::new();
    }
    plan.pull = saves;
    states
}

/// How an attempt ended.
pub(crate) enum Step {
    Done,
    /// It lost a race.
    Restart,
    /// The in-game saves are in place, the save states were left for another run.
    StatesLeft,
}

/// One attempt at one unit.
pub(crate) struct UnitRun<'a, 'c> {
    pub(crate) ctx: &'a SyncContext<'c>,
    pub(crate) unit: &'a SyncUnit,
    pub(crate) key: String,
    /// `games/<sys>/<sha1>/` or `shared/<key>/`.
    pub(crate) prefix: String,
    pub(crate) staging: &'a UnitStaging,
    pub(crate) outcome: &'a mut SyncOutcome,
    pub(crate) index_clean_generation: Option<u64>,
    /// Always empty with [`ConflictRule::AskUser`].
    pub(crate) received: ReceivedFiles,
    /// Memory stick saves that this attempt leaves alone (`drop_case_aliases`).
    pub(crate) unclear_saves: BTreeSet<String>,
}

impl UnitRun<'_, '_> {
    /// `chosen` = the conflicts `options.choice` answered on the first attempt: after
    /// a restart (another PC just committed) the choice applies only to exactly
    /// those conflicts, anything new goes back to the user as `NeedsChoice`.
    /// `saves_first`: with both to download, apply the in-game saves alone, so that they are
    /// there when the job is stopped during the states.
    fn run(
        &mut self,
        options: SyncOptions,
        first: bool,
        saves_first: bool,
        chosen: &mut Option<ConflictSet>,
    ) -> Result<Step, SyncUnitError> {
        self.ctx.progress.set_phase(SyncPhase::Transferring);
        self.check_cancel()?;
        if has_interrupted_stick_write(self.unit.local_dir()) {
            return Err(SyncUnitError::InterruptedSave);
        }
        let base = self.ctx.bases.load(self.unit)?;
        let scope = &self.ctx.scope;
        let pull_only = options.direction == SyncDirection::PullOnly;
        let known_revision = base.as_ref().and_then(|base| {
            let revision = base.remote_rev.as_ref()?;
            (pull_only
                && options.choice.is_none()
                && cloud_files_match_base(self.unit.local_dir(), base, scope))
            .then_some(revision)
        });
        let Some(mut remote) = self.read_remote(known_revision)? else {
            return self.check_cancel().map(|()| Step::Done);
        };
        if pull_only && remote.full.is_none() {
            return self.check_cancel().map(|()| Step::Done);
        }
        let snapshot = snapshot_local_dir(self.unit.local_dir(), base.as_ref(), scope)?;
        if let Some(planned) = remote.planned.as_mut() {
            self.unclear_saves = drop_case_aliases(planned, &snapshot, base.as_ref(), &self.key);
        }
        let mut plan = plan_sync(&snapshot, base.as_ref(), remote.planned.as_ref(), scope);
        leave_out_saves(&mut plan, &self.unclear_saves);
        self.outcome.skipped_large.clone_from(&plan.skipped_large);
        if options.conflict_rule == ConflictRule::NewerWins {
            let (base, remote) = (base.as_ref(), remote.planned.as_ref());
            plan = apply_newer_wins(plan, &snapshot, &self.received, base, remote);
        } else {
            let (dir, remote) = (self.unit.local_dir(), remote.planned.as_ref());
            plan = settle_resume_points(plan, dir, &snapshot, remote);
        }
        if !plan.conflicts.is_empty() {
            let set = conflict_set(&plan.conflicts, remote.planned.as_ref());
            let answered = first || chosen.as_ref() == Some(&set);
            let Some(choice) = options.choice.filter(|_| answered) else {
                self.outcome.conflicts = plan.conflicts;
                self.outcome.status = SyncStatus::NeedsChoice;
                return Ok(Step::Done);
            };
            *chosen = Some(set);
            plan = apply_choice(plan, choice);
        }
        let states_left = match saves_first {
            true => take_out_states(&mut plan),
            false => Vec::new(),
        };
        let cloud_backups = cloud_backup_refs(&plan, base.as_ref(), remote.planned.as_ref());
        if let Some(broken) = self.download(&remote, &plan)? {
            return self.remote_inconsistent(&remote, broken, pull_only);
        }
        crate::late_blob_wait::clear_on_success(self.ctx, self.unit)?;
        let mut applied = self.apply_pull(&plan)?;
        // To the base they are files that could not be placed yet.
        applied.skipped.extend_from_slice(&states_left);
        if let Some(manifest) = &remote.planned {
            if options.conflict_rule == ConflictRule::NewerWins && !applied.pulled.is_empty() {
                let root = self.ctx.data_root;
                self.received
                    .record(root, &self.key, manifest, &applied.pulled)?;
            }
            if pull_only || applied.changed_anything() || !cloud_backups.is_empty() {
                let next = next_base(
                    scope,
                    manifest,
                    &snapshot,
                    &applied,
                    base.as_ref(),
                    cloud_backups.clone(),
                    remote.revision_for_base(),
                );
                self.ctx.bases.save(self.unit, &next)?;
            }
        }
        if !states_left.is_empty() {
            return Ok(Step::StatesLeft);
        }
        if pull_only {
            return Ok(Step::Done);
        }
        self.push(
            &remote,
            &plan,
            &snapshot,
            base.as_ref(),
            &applied,
            &cloud_backups,
        )
    }

    /// `Cancelled` once the job was asked to stop.
    pub(crate) fn check_cancel(&self) -> Result<(), SyncUnitError> {
        if self.ctx.progress.is_cancelled() {
            return Err(SyncUnitError::Cancelled);
        }
        Ok(())
    }

    /// Enters `Applying` (about to touch the save folder) unless cancelled: one atomic
    /// step, so a Play that cancelled a `Transferring` job never races an apply pass.
    pub(crate) fn enter_applying(&self) -> Result<(), SyncUnitError> {
        if self.ctx.progress.enter_applying() {
            Ok(())
        } else {
            Err(SyncUnitError::Cancelled)
        }
    }
}

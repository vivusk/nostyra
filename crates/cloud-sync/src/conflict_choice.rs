//! Conflicts turned into plain plan actions: by the user's answer for the whole unit
//! ("Keep this PC" / "Use cloud"), or per file by [`ConflictRule::NewerWins`]. Only
//! conflicted paths follow the choice; the losing side is backed up by the executor (every
//! pull / local delete backs up the local file; `from_conflict` = KeepLocal marks the cloud
//! copy for a backup before upload).

use crate::base_manifest_store::BaseManifest;
use crate::local_file_snapshot::LocalSnapshot;
use crate::received_files::ReceivedFiles;
use crate::sync_manifest::RemoteManifest;
use crate::three_way_sync_planner::{Conflict, ConflictKind, SyncPlan};

/// Which side wins a unit's conflicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// This PC's files win: upload them (or tombstone a local deletion).
    KeepLocal,
    /// The cloud's files win: download them (or delete locally).
    UseRemote,
}

/// Who settles the conflicts of a unit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ConflictRule {
    /// The user ([`Choice`]); without an answer nothing is written.
    #[default]
    AskUser,
    /// Per file, the change made last. For files where a wrong pick costs the user
    /// nothing but choosing again.
    NewerWins,
}

/// Resolves every conflict of `plan` with `choice`; the resulting actions are tagged
/// in `from_conflict`. A plan without conflicts is returned unchanged.
pub fn apply_choice(plan: SyncPlan, choice: Choice) -> SyncPlan {
    resolve_each(plan, |_| choice)
}

/// Resolves every conflict of `plan` by [`ConflictRule::NewerWins`]. A file that exists wins
/// over a deletion. A local file that only came from the cloud (`received`) is no change made
/// here, so it never wins: its file time is the time of the download. The same second counts
/// as "not newer", so all devices settle on the cloud's file.
///
/// The planner compares content only, so some of its pushes and pulls hide a second change
/// and are settled the same way:
/// - a push over a file another device committed again with the content of the base ("tried
///   the other core and went back"), or of a file that only came from the cloud (of another
///   account);
/// - a pull over a file written again here with the content of the base.
pub(crate) fn apply_newer_wins(
    mut plan: SyncPlan,
    local: &LocalSnapshot,
    received: &ReceivedFiles,
    base: Option<&BaseManifest>,
    remote: Option<&RemoteManifest>,
) -> SyncPlan {
    let live_blob = |manifest: Option<&RemoteManifest>, path: &str| {
        let entry = manifest?.files.get(path)?;
        entry.live_sha().map(|_| entry.blob.clone())
    };
    let only_received = |path: &str| {
        let file = local.files.get(path);
        file.is_some_and(|file| received.changed_at(path, file).is_some())
    };
    let contested_push = |path: &String| {
        let blob = live_blob(remote, path);
        let committed_again = blob != live_blob(base.map(|base| &base.manifest), path);
        blob.is_some() && (committed_again || only_received(path))
    };
    // No stat in the base = unknown; no sha = over the size cap, never sent.
    let written_again_here = |path: &String| {
        let recorded = base.and_then(|base| base.local.get(path));
        let file = local.files.get(path).filter(|file| file.sha256.is_some());
        matches!((recorded, file), (Some(stat), Some(file)) if *stat != file.stat)
    };
    let (mut contested, push): (Vec<String>, _) = plan.push.into_iter().partition(contested_push);
    let (again, pull): (Vec<String>, _) = plan.pull.into_iter().partition(written_again_here);
    contested.extend(again);
    plan.push = push;
    plan.pull = pull;
    plan.conflicts
        .extend(contested.into_iter().map(|path| Conflict {
            path,
            kind: ConflictKind::BothChanged,
        }));
    resolve_each(plan, |conflict| match conflict.kind {
        ConflictKind::LocalDeletedRemoteChanged => Choice::UseRemote,
        ConflictKind::LocalChangedRemoteDeleted => Choice::KeepLocal,
        ConflictKind::BothChanged => {
            let path = &conflict.path;
            let local = local.files.get(path);
            let changed_here = local
                .filter(|_| !only_received(path))
                .map(|file| file.stat.modified_ms / 1000);
            let in_cloud = remote
                .and_then(|remote| remote.files.get(path))
                .map(|entry| entry.modified_at);
            // `None` (not changed here) is below every time.
            if changed_here > in_cloud {
                Choice::KeepLocal
            } else {
                Choice::UseRemote
            }
        }
    })
}

pub(crate) fn resolve_each(mut plan: SyncPlan, choose: impl Fn(&Conflict) -> Choice) -> SyncPlan {
    for conflict in std::mem::take(&mut plan.conflicts) {
        let choice = choose(&conflict);
        let list = match (choice, conflict.kind) {
            (Choice::KeepLocal, ConflictKind::LocalDeletedRemoteChanged) => &mut plan.delete_remote,
            (Choice::KeepLocal, _) => &mut plan.push,
            (Choice::UseRemote, ConflictKind::LocalChangedRemoteDeleted) => &mut plan.delete_local,
            (Choice::UseRemote, _) => &mut plan.pull,
        };
        list.push(conflict.path.clone());
        plan.from_conflict.insert(conflict.path, choice);
    }
    for list in [
        &mut plan.push,
        &mut plan.pull,
        &mut plan.delete_local,
        &mut plan.delete_remote,
    ] {
        list.sort();
    }
    plan.refresh_unchanged_remote();
    plan
}

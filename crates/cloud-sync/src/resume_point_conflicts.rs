//! The resume point is written at every exit, so a game played on two devices has two of
//! them, and asking which to keep would come up all the time. The newer one wins; the
//! executor keeps a backup of the other, as after an answer of the user.
//!
//! Only when nothing else of the game is in conflict: otherwise one answer decides for the
//! in-game save and the resume point together.

use std::path::Path;

use ipc_protocol::{
    StateSidecar, StateSlotId, OWN_CORE_STATE_PREFIX, SIDECAR_FILE_EXT, STATE_FILE_EXT,
    WEB_STATE_PREFIX,
};

use crate::conflict_choice::{resolve_each, Choice};
use crate::disk;
use crate::local_file_snapshot::LocalSnapshot;
use crate::sync_manifest::RemoteManifest;
use crate::three_way_sync_planner::SyncPlan;

/// The stem of a resume point's state or details file.
fn resume_stem(path: &str) -> Option<&str> {
    let (stem, ext) = path.rsplit_once('.')?;
    if ext != STATE_FILE_EXT && ext != SIDECAR_FILE_EXT {
        return None;
    }
    let bare = [WEB_STATE_PREFIX, OWN_CORE_STATE_PREFIX]
        .iter()
        .find_map(|prefix| stem.strip_prefix(prefix))
        .unwrap_or(stem);
    (bare == StateSlotId::Auto.file_stem()).then_some(stem)
}

pub(crate) fn settle_resume_points(
    plan: SyncPlan,
    dir: &Path,
    local: &LocalSnapshot,
    remote: Option<&RemoteManifest>,
) -> SyncPlan {
    let only_resume_points = plan
        .conflicts
        .iter()
        .all(|conflict| resume_stem(&conflict.path).is_some());
    if plan.conflicts.is_empty() || !only_resume_points {
        return plan;
    }
    resolve_each(plan, |conflict| {
        let stem = resume_stem(&conflict.path).unwrap_or_default();
        if made_here(dir, stem, local) > made_in_cloud(stem, remote) {
            Choice::KeepLocal
        } else {
            Choice::UseRemote
        }
    })
}

/// Unix seconds; `None` = there is no such state here. From the details, because the time of
/// a downloaded file is that of the download.
fn made_here(dir: &Path, stem: &str, local: &LocalSnapshot) -> Option<u64> {
    let state = local.files.get(&format!("{stem}.{STATE_FILE_EXT}"))?;
    let details = disk::read(dir.join(format!("{stem}.{SIDECAR_FILE_EXT}"))).ok();
    let created = details
        .and_then(|bytes| serde_json::from_slice::<StateSidecar>(&bytes).ok())
        .map(|details| details.created_at)
        .filter(|created| *created > 0);
    Some(created.unwrap_or(state.stat.modified_ms / 1000))
}

fn made_in_cloud(stem: &str, remote: Option<&RemoteManifest>) -> Option<u64> {
    let entry = remote?.files.get(&format!("{stem}.{STATE_FILE_EXT}"))?;
    entry.live_sha().map(|_| entry.modified_at)
}

#[cfg(test)]
#[path = "resume_point_conflicts_tests.rs"]
mod tests;

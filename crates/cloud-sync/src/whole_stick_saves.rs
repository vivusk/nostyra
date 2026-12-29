//! One save on a PSP memory stick is several files (`ipc_protocol::memory_stick_save`), and
//! files of different moments are no save that a game can load. The planner decides for
//! each file; here its decisions, and what was done of them, are made the same for all
//! files of a save.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ipc_protocol::{stick_save_key, INTERRUPTED_STICK_WRITES};

use crate::base_manifest_store::BaseManifest;
use crate::disk;
use crate::local_save_backups::BackupFolder;
use crate::sync_base_update::AppliedLocal;
use crate::sync_scope_maps::ScopedMaps;
use crate::sync_staging::{join_rel, move_file};
use crate::three_way_sync_planner::{Conflict, ConflictKind, SyncPlan};

/// Whether `path` belongs to one of `saves` (keys of [`stick_save_key`]).
pub(crate) fn is_file_of(saves: &BTreeSet<String>, path: &str) -> bool {
    !saves.is_empty() && stick_save_key(path).is_some_and(|save| saves.contains(&save))
}

/// Whether a save in `dir` waits to be finished at the next start of the game.
pub fn has_interrupted_stick_write(dir: &Path) -> bool {
    INTERRUPTED_STICK_WRITES
        .iter()
        .any(|name| disk::symlink_metadata(dir.join(name)).is_ok())
}

/// Turns every save with a conflict, or with files to send and files to fetch, into
/// conflicts over all its files that differ, so that one answer moves the whole save. In
/// every other save all files that differ go the same way, and it becomes the one of that
/// side without a question.
pub(crate) fn keep_saves_whole(plan: &mut SyncPlan, maps: &ScopedMaps) {
    // Save → something of it goes to the cloud, comes from there.
    let mut ways: BTreeMap<String, (bool, bool)> = BTreeMap::new();
    let mut note = |path: &str, up: bool, down: bool| {
        if let Some(save) = stick_save_key(path) {
            let way = ways.entry(save).or_default();
            *way = (way.0 | up, way.1 | down);
        }
    };
    for path in plan.push.iter().chain(&plan.delete_remote) {
        note(path, true, false);
    }
    for path in plan.pull.iter().chain(&plan.delete_local) {
        note(path, false, true);
    }
    for conflict in &plan.conflicts {
        note(&conflict.path, true, true);
    }
    let contested = ways.into_iter().filter(|(_, way)| *way == (true, true));
    let contested: BTreeSet<String> = contested.map(|(save, _)| save).collect();
    if contested.is_empty() {
        return;
    }
    for list in [
        &mut plan.push,
        &mut plan.delete_remote,
        &mut plan.pull,
        &mut plan.delete_local,
    ] {
        let (moved, kept) = std::mem::take(list)
            .into_iter()
            .partition(|path| is_file_of(&contested, path));
        *list = kept;
        let moved: Vec<String> = moved;
        plan.conflicts.extend(moved.into_iter().map(|path| {
            let is_here = maps.local.contains_key(&path);
            let is_in_cloud = maps.remote.get(&path).is_some_and(Option::is_some);
            let kind = ConflictKind::of(is_here, is_in_cloud);
            Conflict { path, kind }
        }));
    }
    plan.conflicts.sort_by(|a, b| a.path.cmp(&b.path));
}

/// Takes `saves` out of the plan: nothing happens to them on either side.
pub(crate) fn leave_out_saves(plan: &mut SyncPlan, saves: &BTreeSet<String>) {
    if saves.is_empty() {
        return;
    }
    for list in [
        &mut plan.push,
        &mut plan.delete_remote,
        &mut plan.pull,
        &mut plan.delete_local,
        &mut plan.adopt,
    ] {
        list.retain(|path| !is_file_of(saves, path));
    }
    plan.conflicts
        .retain(|conflict| !is_file_of(saves, &conflict.path));
    plan.refresh_unchanged_remote();
}

/// Takes `saves` out of the base written after a commit, which carries them on unseen: with
/// them the next sync would take the local files for a change of what the cloud has.
pub(crate) fn forget_saves(base: &mut BaseManifest, saves: &BTreeSet<String>) {
    if saves.is_empty() {
        return;
    }
    base.manifest
        .files
        .retain(|path, _| !is_file_of(saves, path));
    base.local.retain(|path, _| !is_file_of(saves, path));
    base.remote_rev = None; // it stands for the whole manifest
}

/// Puts the local files of a save back when one of them could not be replaced or removed.
/// All of them then count as skipped, and the next sync starts over with the save.
pub(crate) fn undo_half_saves(dir: &Path, backup: &BackupFolder, applied: &mut AppliedLocal) {
    let half = applied
        .skipped
        .iter()
        .filter_map(|path| stick_save_key(path));
    let half: BTreeSet<String> = half.collect();
    let done = applied.pulled.keys().chain(&applied.deleted);
    let done: Vec<String> = done
        .filter(|path| is_file_of(&half, path))
        .cloned()
        .collect();
    for path in done {
        let (kept, target) = (backup.path_of(&path), join_rel(dir, &path));
        let undone = if disk::is_file(&kept) {
            move_file(&kept, &target).map(|_| ())
        } else {
            disk::remove_file(&target) // there was none before
        };
        match undone {
            Ok(()) => {
                applied.pulled.remove(&path);
                applied.deleted.retain(|deleted| *deleted != path);
                applied.skipped.push(path);
            }
            Err(err) => {
                tracing::warn!(target: "cloud_sync", "cannot put {path} back: {err}");
            }
        }
    }
}

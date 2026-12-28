//! Save-state slots of one game, read straight from its save folder (the files
//! are the source of truth; no DB table): list with sidecar info and thumbnail
//! (the `auto` resume point first, then slots `0..=9`), and delete. Only the states of
//! the core that plays the game now; `other_core_states` counts the rest. Loading a slot
//! is `play_game` with `load_state`; in achievement hardcore every slot is listed
//! but marked not loadable (`achievements_mode`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use ipc_protocol::{
    state_file_for, StateSidecar, StateSlotId, MAX_STATE_SLOT, SIDECAR_FILE_EXT, STATE_FILE_EXT,
    STATE_SLOT_FILE_EXTS, THUMBNAIL_FILE_EXT,
};
use serde::Serialize;
use system_catalog::CoreSpec;
use tauri::{AppHandle, Manager};

use crate::app_state::{lock, AppState};
use crate::cloud_unit_guard::ensure_unit_idle;
use crate::command_error::{CommandError, CommandResult};
use crate::commands::achievements_mode::{block_loads_in_hardcore, hardcore_for_game};
use crate::commands::blocking::run_blocking;
use crate::commands::game_data_target::GameDataTarget;
use crate::commands::state_load_rule::StateLoadRule;

/// One used slot (`slotN.state` or `auto.state` exists).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveStateSlot {
    /// `0..=9`, or `"auto"` for the resume point.
    pub slot: StateSlotId,
    /// Registry id of the core the state belongs to: Delete sends it back, because the same
    /// slot number of another core is another state. Empty for an unknown system.
    pub core_id: &'static str,
    /// Unix seconds: the sidecar's `created_at`, else the state file's mtime. Also
    /// the thumbnail URL's cache-buster (a re-save rewrites the PNG in place).
    pub created_at: i64,
    /// `None` when the sidecar is missing or unreadable.
    pub core_name: Option<String>,
    pub core_version: Option<String>,
    /// Absolute `slotN.png` / `auto.png` path (served via the asset protocol), if written.
    pub thumbnail_path: Option<String>,
    pub size_bytes: u64,
    /// Why the runner would refuse this state ("Made by another Dolphin version",
    /// "Made from another disc or revision"); `None` = loadable.
    pub incompatible_reason: Option<String>,
}

/// The folder a session of `target` keeps its states in on this device.
fn states_dir(data_root: &Path, target: &GameDataTarget) -> CommandResult<Option<PathBuf>> {
    #[cfg(mobile)]
    return crate::mobile_resume_location::session_saves_dir(data_root, target, || {
        crate::mobile_save_owner::owner_key(data_root)
    })
    .map_err(|error| CommandError::new("storage", error.to_string()));
    #[cfg(not(mobile))]
    Ok(target.saves_dir(data_root))
}

/// Used slots of `game_id`: the resume point first, then numbered slots lowest
/// first. A game without a usable ROM path has none.
#[tauri::command]
pub async fn list_save_states(app: AppHandle, game_id: i64) -> CommandResult<Vec<SaveStateSlot>> {
    run_blocking(move || {
        let state = app.state::<AppState>();
        let target = GameDataTarget::load(&state, game_id)?;
        let Some(dir) = states_dir(&state.paths.data_root, &target)? else {
            return Ok(Vec::new());
        };
        let mut slots = list_slots(&dir, &StateLoadRule::for_game(&state, &target)?);
        if hardcore_for_game(&state.paths.data_root, &target) {
            block_loads_in_hardcore(&mut slots);
        }
        Ok(slots)
    })
    .await
}

/// Removes `slotN.*` or `auto.*` (state, sidecar, thumbnail) of `core_id`, the core the
/// list was made for. Refused when another core plays the game by now (the choice may
/// arrive from another device while the list is open) and (`busy`) while this game runs or a
/// cloud sync holds its folder: the session lock is held throughout, so neither Play nor a
/// cloud unit can start mid-delete.
#[tauri::command]
pub async fn delete_save_state(
    app: AppHandle,
    game_id: i64,
    slot: StateSlotId,
    core_id: String,
) -> CommandResult<()> {
    run_blocking(move || {
        let slot = validated(slot)?;
        let state = app.state::<AppState>();
        let target = GameDataTarget::load_identified(&state, game_id)?;
        let Some(dir) = states_dir(&state.paths.data_root, &target)? else {
            return Err(CommandError::invalid(
                "The ROM file was not found. Rescan your library.",
            ));
        };
        let session = lock(&state.session);
        ensure_unit_idle(session.as_ref(), &state.cloud, game_id, &target)?;
        let prefix = listed_core_prefix(target.core(&state.paths.data_root), &core_id)?;
        delete_slot_files(&dir, prefix, slot).map_err(|err| {
            CommandError::new("storage", format!("Cannot delete the save: {err}"))
        })?;
        drop(session);
        tracing::info!(game_id, %slot, "save state deleted");
        Ok(())
    })
    .await
}

/// The state file prefix of `core`, which plays the game now, if the list the user sees was
/// made for it.
pub(super) fn listed_core_prefix(
    core: Option<&CoreSpec>,
    listed_core_id: &str,
) -> CommandResult<&'static str> {
    if core.map_or("", |core| core.id) != listed_core_id {
        return Err(CommandError::invalid(
            "The core of this system has changed. Nothing was deleted; the list now shows the save states of the new core.",
        ));
    }
    Ok(core.map_or("", |core| core.state_stem_prefix))
}

/// Runner arguments that load `slot` at start (`play_game`: `--load-state 3|auto`),
/// after validating it; empty without a slot. The runner adds the name prefix of the
/// core it loads.
pub fn load_state_args(slot: Option<StateSlotId>) -> CommandResult<Vec<OsString>> {
    let Some(slot) = slot else {
        return Ok(Vec::new());
    };
    let slot = validated(slot)?;
    Ok(vec!["--load-state".into(), slot.to_string().into()])
}

/// The slot after a round trip through its validated spelling, so an
/// out-of-range `Numbered` can never reach a file name or the runner.
fn validated(slot: StateSlotId) -> CommandResult<StateSlotId> {
    slot.to_string().parse().map_err(|_| {
        CommandError::invalid(format!(
            "Save slot {slot} does not exist (0–{MAX_STATE_SLOT} or auto)."
        ))
    })
}

/// Every slot in `dir` that holds a state file of `rule`'s core, resume point first,
/// each checked against `rule`; other files are ignored.
pub(super) fn list_slots(dir: &Path, rule: &StateLoadRule) -> Vec<SaveStateSlot> {
    std::iter::once(StateSlotId::Auto)
        .chain((0..=MAX_STATE_SLOT).map(StateSlotId::Numbered))
        .filter_map(|slot| read_slot(dir, slot, rule))
        .collect()
}

fn read_slot(dir: &Path, slot: StateSlotId, rule: &StateLoadRule) -> Option<SaveStateSlot> {
    let file = |ext| state_file_for(dir, rule.state_stem_prefix, slot, ext);
    let meta = std::fs::metadata(file(STATE_FILE_EXT)).ok()?;
    if !meta.is_file() {
        return None;
    }
    let sidecar = std::fs::read(file(SIDECAR_FILE_EXT))
        .ok()
        .and_then(|raw| serde_json::from_slice::<StateSidecar>(&raw).ok());
    let mtime = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs());
    let created_at = sidecar.as_ref().map_or(mtime, |s| s.created_at);
    let thumbnail = file(THUMBNAIL_FILE_EXT);
    Some(SaveStateSlot {
        slot,
        core_id: rule.core_id,
        incompatible_reason: sidecar.as_ref().and_then(|s| rule.incompatible_reason(s)),
        created_at: i64::try_from(created_at).unwrap_or(i64::MAX),
        core_name: sidecar.as_ref().map(|s| s.core_name.clone()),
        core_version: sidecar.map(|s| s.core_version),
        thumbnail_path: thumbnail
            .is_file()
            .then(|| thumbnail.to_string_lossy().into_owned()),
        size_bytes: meta.len(),
    })
}

/// Deletes the slot's files that exist (`prefix` = the core's `state_stem_prefix`).
/// State first: once it is gone the slot no longer lists, so a later failure only
/// leaves orphan files a re-save overwrites.
pub(super) fn delete_slot_files(
    dir: &Path,
    prefix: &str,
    slot: StateSlotId,
) -> std::io::Result<()> {
    for ext in STATE_SLOT_FILE_EXTS {
        match std::fs::remove_file(state_file_for(dir, prefix, slot, ext)) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "save_state_commands_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "save_state_web_files_tests.rs"]
mod web_files_tests;

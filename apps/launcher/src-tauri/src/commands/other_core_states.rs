//! Save states of a game made with another core than the one that plays it now. They
//! have file names of their own (`CoreSpec::state_stem_prefix`), so they are kept but
//! not listed; the save list says how many there are.

use std::path::{Path, PathBuf};

use ipc_protocol::{state_file_for, StateSlotId, MAX_STATE_SLOT, STATE_FILE_EXT};
use serde::Serialize;
use system_catalog::{cores_for_system, CoreSpec};
use tauri::{AppHandle, Manager};

use crate::app_state::AppState;
#[cfg(mobile)]
use crate::command_error::CommandError;
use crate::command_error::CommandResult;
use crate::commands::blocking::run_blocking;
use crate::commands::game_data_target::GameDataTarget;

/// States another core of the game's system has saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherCoreStates {
    pub core_name: &'static str,
    /// Used slots, the resume point included.
    pub count: usize,
}

/// Cores with kept states of `game_id` that the current core cannot use (empty when
/// there are none). Apart from `list_save_states`, whose array shape is fixed.
#[tauri::command]
pub async fn get_other_core_states(
    app: AppHandle,
    game_id: i64,
) -> CommandResult<Vec<OtherCoreStates>> {
    run_blocking(move || {
        let state = app.state::<AppState>();
        let data_root = &state.paths.data_root;
        let target = GameDataTarget::load(&state, game_id)?;
        let Some(core) = target.core(data_root) else {
            return Ok(Vec::new());
        };
        count_states_of_others(&target.system, core.state_stem_prefix, |other| {
            states_dir_of(data_root, &target, other)
        })
    })
    .await
}

/// The folder `core` keeps its states of `target` in on this device (`None`: the game has
/// none).
#[cfg(not(mobile))]
fn states_dir_of(
    data_root: &Path,
    target: &GameDataTarget,
    _core: &CoreSpec,
) -> CommandResult<Option<PathBuf>> {
    Ok(target.saves_dir(data_root))
}

/// Mobile: some standard cores have a private folder.
#[cfg(mobile)]
fn states_dir_of(
    data_root: &Path,
    target: &GameDataTarget,
    core: &CoreSpec,
) -> CommandResult<Option<PathBuf>> {
    let account = || crate::mobile_save_owner::owner_key(data_root);
    let location = crate::mobile_resume_location::resume_location(data_root, target, core, account)
        .map_err(|error| CommandError::new("storage", error.to_string()))?;
    Ok(location.map(|location| location.into_folder()))
}

/// Counts per state prefix other than `used_prefix`, named after its first core.
/// `dir_of`: the folder a core keeps its states in.
fn count_states_of_others(
    system_id: &str,
    used_prefix: &str,
    dir_of: impl Fn(&CoreSpec) -> CommandResult<Option<PathBuf>>,
) -> CommandResult<Vec<OtherCoreStates>> {
    let mut counted = vec![used_prefix];
    let mut others = Vec::new();
    for core in cores_for_system(system_id) {
        let prefix = core.state_stem_prefix;
        if counted.contains(&prefix) {
            continue;
        }
        counted.push(prefix);
        let Some(dir) = dir_of(core)? else {
            continue;
        };
        let count = (0..=MAX_STATE_SLOT)
            .map(StateSlotId::Numbered)
            .chain([StateSlotId::Auto])
            .filter(|slot| state_file_for(&dir, prefix, *slot, STATE_FILE_EXT).is_file())
            .count();
        if count > 0 {
            others.push(OtherCoreStates {
                core_name: core.display_name,
                count,
            });
        }
    }
    Ok(others)
}

#[cfg(test)]
#[path = "save_state_per_core_tests.rs"]
mod tests;
